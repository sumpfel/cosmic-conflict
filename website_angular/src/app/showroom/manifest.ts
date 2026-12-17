/** Form von assets/3d/manifest.json (erzeugt von website/tools/sync_assets.py). */
export interface Weapon {
  damage: number;
  range: number;
  cooldown?: number;
  ground: boolean;
  space: boolean;
  kind?: string;
}

export interface ModelInfo {
  key: string;
  name: string;
  category: string;
  categoryLabel: string;
  hp?: number;
  speed?: number;
  cost?: Partial<Record<'metal' | 'crystal' | 'gas', number>>;
  weapon?: Weapon;
  ao?: boolean;
}

export interface MaterialSpec {
  tint: [number, number, number];
  rough: number;
  metal: number;
  emissive: [number, number, number];
  tex?: string;
  team?: boolean;
  teamGlow?: boolean;
  additive?: boolean;
  alpha?: number;
}

export interface Manifest {
  models: ModelInfo[];
  materials: Record<string, MaterialSpec>;
  playerColors: [number, number, number][];
}

export type ViewMode = 'pbr' | 'clay' | 'wire';

export interface ViewOptions {
  spin: number;
  team: number;
  /** Grad */
  angle: number;
  /** Grad */
  pitch: number;
  zoom: number;
}

/** Was eine einzelne 3D-Ansicht nach außen anbietet. */
export interface ShowroomView {
  setModel(key: string): Promise<void>;
  setTeam(team: number): void;
  setMode(mode: ViewMode): void;
}
