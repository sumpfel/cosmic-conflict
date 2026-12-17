/* ==========================================================================
   Cosmic Conflict – 3D-Showroom (three.js)
   Portiert aus website/js/showroom.js. Zeigt die echten Spielmodelle
   (assets/3d/, erzeugt von website/tools/sync_assets.py) mit denselben
   Material-Slots wie das Spiel.

   Alle Ansichten teilen sich EINEN WebGL-Canvas (fixiert über der Seite, ohne
   Mausereignisse); jede Ansicht wird per Scissor in ihren Rahmen gezeichnet.

   Wird nur im Browser und erst bei Bedarf geladen (dynamic import im
   Showroom-Service), damit three.js nicht im Start-Bundle landet.
   ========================================================================== */
import * as THREE from 'three';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';
import { RoomEnvironment } from 'three/addons/environments/RoomEnvironment.js';
import type { Manifest, ModelInfo, ShowroomView, ViewMode, ViewOptions } from './manifest';

const BASE = 'assets/3d/';
const EMISSIVE_SCALE = 0.28; // Bevy-Emissive (HDR) → three.js

export interface ShowroomCore {
  manifest: Manifest;
  byKey: Map<string, ModelInfo>;
  createView(el: HTMLElement, opts: ViewOptions): ShowroomView;
  removeView(view: ShowroomView): void;
}

export async function createShowroom(): Promise<ShowroomCore> {
  const reduceMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;

  /* ---------- Grundgerüst ---------- */
  const renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true, powerPreference: 'high-performance' });
  // Canvas darf nicht größer als ~8192 px werden, sonst wird er gestreckt
  const pixelRatio = () =>
    Math.min(window.devicePixelRatio, 2, 8000 / Math.max(window.innerWidth, window.innerHeight));
  renderer.setPixelRatio(pixelRatio());
  renderer.setSize(window.innerWidth, window.innerHeight, false);
  renderer.setClearColor(0x000000, 0);
  renderer.toneMapping = THREE.ACESFilmicToneMapping;
  renderer.toneMappingExposure = 1.05;
  renderer.domElement.className = 'showroom-canvas';
  renderer.domElement.setAttribute('aria-hidden', 'true');
  document.body.appendChild(renderer.domElement);

  const pmrem = new THREE.PMREMGenerator(renderer);
  const envMap = pmrem.fromScene(new RoomEnvironment(), 0.04).texture;
  const maxAniso = Math.min(8, renderer.capabilities.getMaxAnisotropy());

  const manifest: Manifest = await fetch(BASE + 'manifest.json').then((r) => {
    if (!r.ok) throw new Error('manifest ' + r.status);
    return r.json();
  });
  const byKey = new Map(manifest.models.map((m) => [m.key, m]));
  const colors = manifest.playerColors;

  /* ---------- Texturen & Materialien ---------- */
  const texLoader = new THREE.TextureLoader();
  const texCache = new Map<string, THREE.Texture>();
  function tex(url: string, srgb: boolean, channel = 0): THREE.Texture {
    let t = texCache.get(url);
    if (!t) {
      t = texLoader.load(url);
      t.flipY = false; // glTF-Konvention
      t.wrapS = t.wrapT = THREE.RepeatWrapping;
      t.anisotropy = maxAniso;
      t.colorSpace = srgb ? THREE.SRGBColorSpace : THREE.NoColorSpace;
      t.channel = channel;
      texCache.set(url, t);
    }
    return t;
  }

  const matCache = new Map<string, THREE.Material>();
  function slotMaterial(slot: string, modelKey: string, team: number): THREE.Material {
    const spec = manifest.materials[slot] || manifest.materials['Hull'];
    const usesTeam = spec && (spec.team || spec.teamGlow);
    const id = `${modelKey}|${slot}|${usesTeam ? team : '-'}`;
    const cached = matCache.get(id);
    if (cached) return cached;

    const m = new THREE.MeshStandardMaterial({ envMapIntensity: 0.9 });
    if (spec) {
      const [r, g, b] = spec.team ? colors[team % colors.length] : spec.tint;
      m.color.setRGB(r / 255, g / 255, b / 255, THREE.SRGBColorSpace);
      m.roughness = spec.rough;
      m.metalness = spec.metal;
      if (spec.tex) {
        const dir = `${BASE}textures/${spec.tex}/`;
        m.map = tex(dir + 'albedo.jpg', true);
        m.normalMap = tex(dir + 'normal.jpg', false);
        m.roughnessMap = m.metalnessMap = tex(dir + 'arm.jpg', false);
      }
      if (byKey.get(modelKey)?.ao && !spec.additive) {
        m.aoMap = tex(`${BASE}ao/${modelKey}.jpg`, false, 1);
      }
      let e = spec.emissive;
      if (spec.teamGlow) {
        const [cr, cg, cb] = colors[team % colors.length];
        const c = new THREE.Color().setRGB(cr / 255, cg / 255, cb / 255, THREE.SRGBColorSpace);
        e = [0.6 + c.r * 6, 0.6 + c.g * 6, 0.6 + c.b * 6];
      }
      const peak = Math.max(...e);
      if (peak > 0) {
        m.emissive.setRGB(e[0] / peak, e[1] / peak, e[2] / peak, THREE.LinearSRGBColorSpace);
        m.emissiveIntensity = Math.min(peak * EMISSIVE_SCALE, 4);
      }
      if (spec.additive) {
        m.transparent = true;
        m.opacity = spec.alpha ?? 1;
        m.blending = THREE.AdditiveBlending;
        m.depthWrite = false;
      }
    }
    matCache.set(id, m);
    return m;
  }

  const clayMat = new THREE.MeshStandardMaterial({ color: 0xbdb8ae, roughness: 0.85, metalness: 0 });
  const wireMat = new THREE.MeshBasicMaterial({ color: 0xfa8c28, wireframe: true, transparent: true, opacity: 0.55 });

  /* ---------- Modelle laden ---------- */
  const gltfLoader = new GLTFLoader();
  const modelCache = new Map<string, Promise<THREE.Object3D>>();
  function loadModel(key: string): Promise<THREE.Object3D> {
    let p = modelCache.get(key);
    if (!p) {
      p = gltfLoader.loadAsync(`${BASE}models/${key}.glb`).then((g) => g.scene);
      modelCache.set(key, p);
    }
    return p;
  }

  // Weicher Schatten unter dem Modell
  const shadowTex = (() => {
    const c = document.createElement('canvas');
    c.width = c.height = 128;
    const g = c.getContext('2d')!;
    const grd = g.createRadialGradient(64, 64, 0, 64, 64, 64);
    grd.addColorStop(0, 'rgba(0,0,0,0.55)');
    grd.addColorStop(1, 'rgba(0,0,0,0)');
    g.fillStyle = grd;
    g.fillRect(0, 0, 128, 128);
    return new THREE.CanvasTexture(c);
  })();

  /* ---------- Eine Ansicht ---------- */
  class View implements ShowroomView {
    visible = false;
    radius = 0;
    readonly scene = new THREE.Scene();
    readonly camera = new THREE.PerspectiveCamera(28, 1, 0.01, 1000);
    private readonly pivot = new THREE.Group();
    private readonly shadow: THREE.Mesh;
    private readonly spin: number;
    private readonly angle: number;
    private readonly pitch: number;
    private readonly zoom: number;
    private team: number;
    private mode: ViewMode = 'pbr';
    private key?: string;
    private meshes: THREE.Mesh[] = [];
    private lastInteract = 0;
    private readonly unbind: () => void;

    constructor(readonly el: HTMLElement, opts: ViewOptions) {
      this.spin = reduceMotion ? 0 : opts.spin;
      this.team = opts.team;
      this.angle = THREE.MathUtils.degToRad(opts.angle);
      this.pitch = THREE.MathUtils.degToRad(opts.pitch);
      this.zoom = opts.zoom;

      this.scene.environment = envMap;
      const key = new THREE.DirectionalLight(0xfff0dc, 2.4);
      key.position.set(5, 8, 6);
      const rim = new THREE.DirectionalLight(0x9fc2ff, 1.8);
      rim.position.set(-6, 3, -7);
      this.scene.add(key, rim, new THREE.HemisphereLight(0xc8d6ff, 0x1a1612, 0.35));
      this.scene.add(this.pivot);

      this.shadow = new THREE.Mesh(
        new THREE.PlaneGeometry(1, 1),
        new THREE.MeshBasicMaterial({ map: shadowTex, transparent: true, depthWrite: false }),
      );
      this.shadow.rotation.x = -Math.PI / 2;
      this.scene.add(this.shadow);

      this.unbind = this.bindDrag();
    }

    async setModel(key: string): Promise<void> {
      this.key = key;
      const info = byKey.get(key);
      const el = this.el;
      el.classList.remove('is-loaded', 'is-missing');
      el.classList.add('is-loading');
      if (!info) {
        el.classList.replace('is-loading', 'is-missing');
        el.dataset['status'] = `Modell „${key}“ fehlt – sync_assets.py ausführen`;
        return;
      }
      let src: THREE.Object3D;
      try {
        src = await loadModel(key);
      } catch (err) {
        console.warn(err);
        el.classList.replace('is-loading', 'is-missing');
        el.dataset['status'] = `Modell „${key}“ konnte nicht geladen werden`;
        return;
      }
      if (this.key !== key) return; // inzwischen anderes Modell gewählt
      const obj = src.clone(true);
      this.pivot.clear();
      this.pivot.rotation.set(0, this.angle, 0);
      this.pivot.add(obj);
      this.meshes = [];
      obj.traverse((o) => {
        if ((o as THREE.Mesh).isMesh) {
          o.userData['slot'] = o.name.split('_').pop();
          this.meshes.push(o as THREE.Mesh);
        }
      });
      this.applyMaterials();
      this.frame(obj);
      el.classList.replace('is-loading', 'is-loaded');
    }

    private applyMaterials(): void {
      for (const o of this.meshes) {
        if (this.mode === 'clay') o.material = clayMat;
        else if (this.mode === 'wire') o.material = wireMat;
        else o.material = slotMaterial(o.userData['slot'], this.key!, this.team);
      }
    }

    setMode(mode: ViewMode): void {
      this.mode = mode;
      this.applyMaterials();
    }

    setTeam(team: number): void {
      this.team = team;
      this.applyMaterials();
    }

    private frame(obj: THREE.Object3D): void {
      const box = new THREE.Box3().setFromObject(obj);
      const center = box.getCenter(new THREE.Vector3());
      obj.position.sub(center); // Drehachse = Mitte des Modells
      const sphere = box.getBoundingSphere(new THREE.Sphere());
      this.radius = sphere.radius;
      const s = this.radius * 2.1;
      this.shadow.scale.set(s, s, 1);
      this.shadow.position.y = box.min.y - center.y - this.radius * 0.02;
      this.updateCamera();
    }

    updateCamera(): void {
      if (!this.radius) return;
      const rect = this.el.getBoundingClientRect();
      const aspect = Math.max(rect.width, 1) / Math.max(rect.height, 1);
      this.camera.aspect = aspect;
      const vfov = THREE.MathUtils.degToRad(this.camera.fov);
      const hfov = 2 * Math.atan(Math.tan(vfov / 2) * aspect);
      const dist = this.radius / Math.sin(Math.min(vfov, hfov) / 2) / this.zoom;
      this.camera.position.set(0, Math.sin(this.pitch) * dist, Math.cos(this.pitch) * dist);
      this.camera.near = dist / 100;
      this.camera.far = dist * 10;
      this.camera.lookAt(0, 0, 0);
      this.camera.updateProjectionMatrix();
    }

    private bindDrag(): () => void {
      let lastX: number | null = null;
      const el = this.el;
      const down = (e: PointerEvent) => {
        lastX = e.clientX;
        el.setPointerCapture(e.pointerId);
        el.classList.add('is-dragging');
      };
      const move = (e: PointerEvent) => {
        if (lastX === null) return;
        this.pivot.rotation.y += (e.clientX - lastX) * 0.012;
        lastX = e.clientX;
        this.lastInteract = performance.now();
      };
      const end = () => {
        lastX = null;
        el.classList.remove('is-dragging');
        this.lastInteract = performance.now();
      };
      el.addEventListener('pointerdown', down);
      el.addEventListener('pointermove', move);
      el.addEventListener('pointerup', end);
      el.addEventListener('pointercancel', end);
      return () => {
        el.removeEventListener('pointerdown', down);
        el.removeEventListener('pointermove', move);
        el.removeEventListener('pointerup', end);
        el.removeEventListener('pointercancel', end);
      };
    }

    tick(dt: number, now: number): void {
      if (this.spin && now - this.lastInteract > 1500) {
        this.pivot.rotation.y += (dt * this.spin * (Math.PI * 2)) / 10;
      }
    }

    dispose(): void {
      this.unbind();
      this.pivot.clear();
    }
  }

  /* ---------- Ansichten verwalten ---------- */
  const views = new Set<View>();
  const byEl = new Map<Element, View>();
  const io = new IntersectionObserver(
    (entries) =>
      entries.forEach((e) => {
        const v = byEl.get(e.target);
        if (v) v.visible = e.isIntersecting;
      }),
    { rootMargin: '200px 0px' },
  );
  const ro = new ResizeObserver(() => views.forEach((v) => v.updateCamera()));
  ro.observe(document.body);
  window.addEventListener('resize', () => {
    renderer.setPixelRatio(pixelRatio());
    renderer.setSize(window.innerWidth, window.innerHeight, false);
    views.forEach((v) => v.updateCamera());
  });

  /* ---------- Render-Schleife ---------- */
  let last = performance.now();
  renderer.setAnimationLoop((now) => {
    const dt = Math.min((now - last) / 1000, 0.1);
    last = now;
    const H = window.innerHeight;
    const W = window.innerWidth;
    renderer.setScissorTest(false);
    renderer.clear();
    renderer.setScissorTest(true);
    for (const v of views) {
      if (!v.visible || !v.radius) continue;
      v.tick(dt, now);
      const r = v.el.getBoundingClientRect();
      if (r.bottom < 0 || r.top > H || r.right < 0 || r.left > W || r.width === 0) continue;
      const y = H - r.bottom;
      renderer.setViewport(r.left, y, r.width, r.height);
      renderer.setScissor(r.left, y, r.width, r.height);
      renderer.render(v.scene, v.camera);
    }
  });

  return {
    manifest,
    byKey,
    createView(el, opts) {
      const v = new View(el, opts);
      views.add(v);
      byEl.set(el, v);
      io.observe(el);
      return v;
    },
    removeView(view) {
      const v = view as View;
      io.unobserve(v.el);
      byEl.delete(v.el);
      views.delete(v);
      v.dispose();
    },
  };
}
