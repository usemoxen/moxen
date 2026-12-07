import {
  addPixel,
  noise,
  smoothstep,
  splat,
  type Frame,
  type Pointer,
  type SceneEngine,
  type SceneWindow,
} from "./raster.js";

/**
 * Neon (Ne, Z=10) — architectural noble-gas light sculpture in a quiet obsidian
 * gallery (shared identity with desktop `neon.wgsl`).
 *
 * Replaces the old atom-ring + choppy-water layout with two serene, hand-bent
 * continuous neon glass ribbons sweeping across the right flank of a midnight-
 * cobalt darkroom:
 * - primary tube in authentic 640 nm vermilion-scarlet with crimson-magenta
 *   halation and slow-drifting plasma striations;
 * - counter-sweeping secondary tube in 585 nm warm amber-coral weaving in 3D
 *   depth across the primary arc;
 * - seamless diffused matte-glass floor sheen along the bottom edge (no hard
 *   horizon rule);
 * - periodic 18 s excitation breath (`EXCITE_PERIOD`) pulsing softly along the
 *   tubes;
 * - under the pointer, a soft capacitive crimson-vermilion ionized halo that
 *   follows the cursor and illuminates the nearest tube.
 */

type RGB = readonly [number, number, number];

const MIDNIGHT: RGB = [0.02, 0.04, 0.11];
const MAGENTA_HALO: RGB = [0.88, 0.08, 0.34];
const VERMILION: RGB = [1.0, 0.2, 0.06];
const CORAL: RGB = [1.0, 0.44, 0.15];
const CORE: RGB = [1.0, 0.92, 0.82];

export const SLOW_STEP = 0.25;
export const EXCITE_PERIOD = 18;

interface TubePoint {
  x: number;
  y: number;
  z: number;
}

function tubeAPoint(s: number, fw: number, fh: number, t: number): TubePoint {
  const minD = Math.min(fw, fh);
  const drift = Math.sin(t * 0.18) * 0.012;
  const x = fw * (0.76 + 0.115 * Math.sin(s * Math.PI * 1.35 + 0.25 + t * 0.07) - 0.035 * Math.cos(s * Math.PI * 2.0));
  const y = fh * (0.1 + s * 0.72 + 0.04 * Math.sin(s * Math.PI * 1.8 + t * 0.12) + drift);
  const z = Math.sin(s * Math.PI * 1.5 - 0.3 + t * 0.09);
  return { x: x + z * minD * 0.012, y, z };
}

function tubeBPoint(s: number, fw: number, fh: number, t: number): TubePoint {
  const minD = Math.min(fw, fh);
  const x = fw * (0.64 + 0.26 * s + 0.065 * Math.sin(s * Math.PI * 1.6 - 0.6 - t * 0.08));
  const y = fh * (0.66 - 0.44 * s + 0.12 * Math.sin(s * Math.PI * 1.1 + 0.15 + t * 0.09));
  const z = Math.cos(s * Math.PI * 1.4 + 0.4 - t * 0.08);
  return { x: x - z * minD * 0.01, y, z };
}

function sampleTube(fn: (s: number, fw: number, fh: number, t: number) => TubePoint, fw: number, fh: number, t: number, steps: number): TubePoint[] {
  const pts: TubePoint[] = [];
  for (let i = 0; i <= steps; i++) pts.push(fn(i / steps, fw, fh, t));
  return pts;
}

function paintTube(
  frame: Frame,
  win: SceneWindow,
  pts: readonly TubePoint[],
  primary: RGB,
  halo: RGB,
  t: number,
  phase: number,
  surge: number,
  tubeScale: number,
  intensity: number,
): void {
  const n = pts.length - 1;
  const pulsePos = (((t * 0.22 + phase) % 1) + 1) % 1;

  for (let i = 0; i < n; i++) {
    const a = pts[i]!;
    const b = pts[i + 1]!;
    const s = (i + 0.5) / n;
    const endFade = smoothstep(0, 0.1, s) * smoothstep(1, 0.9, s);
    const depth = 0.78 + 0.24 * ((a.z + b.z) * 0.5);
    const stria = 0.82 + 0.18 * Math.sin(s * 34 - t * 2.2 + phase);
    const wave = 1 + surge * 0.55 * Math.exp(-Math.pow((s - pulsePos) * 5, 2));
    const gain = endFade * depth * stria * wave * intensity;

    const dx = b.x - a.x;
    const dy = b.y - a.y;
    const sub = Math.max(1, Math.ceil(Math.hypot(dx, dy) * 1.3));
    const norm = 1 / sub;
    for (let k = 0; k < sub; k++) {
      const f = (k + 0.5) / sub;
      const fx = a.x + dx * f;
      const fy = a.y + dy * f;
      const gHalo = 0.085 * gain * norm;
      const gPrim = 0.34 * gain * norm;
      const gCore = 0.28 * gain * norm;
      // Wide crimson-magenta halation
      splat(frame, win, fx, fy, 4.8 * tubeScale * depth, halo[0] * gHalo, halo[1] * gHalo, halo[2] * gHalo);
      // Primary 585–640 nm glowing plasma bore
      splat(frame, win, fx, fy, 1.9 * tubeScale * depth, primary[0] * gPrim, primary[1] * gPrim, primary[2] * gPrim);
      // Warm incandescent plasma centerline
      splat(frame, win, fx, fy, 0.85 * tubeScale, CORE[0] * gCore, CORE[1] * gCore, CORE[2] * gCore);
    }
  }
}

export function createNeonScene(): SceneEngine {
  return {
    frameMs: 55,
    paint(frame: Frame, win: SceneWindow, t: number, pointer: Pointer | null) {
      const fw = win.fieldWidth;
      const fh = win.fieldHeight * 2;
      const minD = Math.min(fw, fh);
      const tubeScale = Math.max(0.85, Math.min(1.55, minD / 42));

      const surge = Math.pow(Math.max(0, Math.sin((t * Math.PI * 2) / EXCITE_PERIOD)), 10);
      const ox = win.x;
      const oy = win.y * 2;

      const ptsA = sampleTube(tubeAPoint, fw, fh, t, 28);
      const ptsB = sampleTube(tubeBPoint, fw, fh, t, 28);

      // 1. Quiet obsidian darkroom ambient with cool cobalt contrast and diffused bottom sheen
      for (let py = 0; py < win.height * 2; py++) {
        const y = oy + py + 0.5;
        const uy = y / fh;
        const floorZone = smoothstep(0.76, 0.99, uy);
        for (let px = 0; px < win.width; px++) {
          const x = ox + px + 0.5;
          const ux = x / fw;
          const o = (py * win.width + px) * 3;

          const n = noise(ux * 3.0 + t * 0.03, uy * 3.0);
          const dCobalt = Math.hypot((ux - 0.65) * 1.1, uy - 0.32);
          const cobalt = Math.exp(-dCobalt * dCobalt * 2.2) * (0.28 + 0.16 * n);
          const dSculpt = Math.hypot((ux - 0.76) * 1.5, (uy - 0.44) * 1.2);
          const spill = Math.exp(-dSculpt * dSculpt * 1.8) * (0.045 + 0.025 * surge);

          // Seamless matte-glass lower sheen catching warm vermilion/magenta light
          const floorGlow = floorZone * Math.exp(-Math.pow((ux - 0.74) * 2.4, 2)) * (0.08 + 0.04 * n);

          frame.light[o] = MIDNIGHT[0] * cobalt + MAGENTA_HALO[0] * spill + VERMILION[0] * floorGlow;
          frame.light[o + 1] = MIDNIGHT[1] * cobalt + MAGENTA_HALO[1] * spill + VERMILION[1] * floorGlow * 0.7;
          frame.light[o + 2] = MIDNIGHT[2] * cobalt + MAGENTA_HALO[2] * spill + MAGENTA_HALO[2] * floorGlow * 0.8;
        }
      }

      // 2. Softly reflected sculpture sheen along the bottom obsidian surface (no hard horizon line)
      const reflA: TubePoint[] = ptsA.map((p) => ({
        x: p.x + (noise(p.y * 0.08, t * 0.3) - 0.5) * 3.2,
        y: fh * 0.85 + (fh * 0.85 - p.y) * 0.45,
        z: p.z,
      }));
      paintTube(frame, win, reflA, VERMILION, MAGENTA_HALO, t, 0, surge, tubeScale * 1.65, 0.16);

      // 3. Sculptural interlocking neon tubes (B slightly behind, A primary hero)
      paintTube(frame, win, ptsB, CORAL, VERMILION, t, 2.3, surge, tubeScale * 0.92, 0.84);
      paintTube(frame, win, ptsA, VERMILION, MAGENTA_HALO, t, 0, surge, tubeScale, 1.0);

      // 4. Pointer capacitive ionized halo (smoothly scaled by pointer.strength)
      if (pointer && pointer.strength > 0.02) {
        const str = pointer.strength;
        splat(frame, win, pointer.x, pointer.y, 6.2 * tubeScale, MAGENTA_HALO[0] * 0.22 * str, MAGENTA_HALO[1] * 0.22 * str, MAGENTA_HALO[2] * 0.22 * str);
        splat(frame, win, pointer.x, pointer.y, 2.6 * tubeScale, VERMILION[0] * 0.36 * str, VERMILION[1] * 0.36 * str, VERMILION[2] * 0.36 * str);
        splat(frame, win, pointer.x, pointer.y, 1.0 * tubeScale, CORE[0] * 0.32 * str, CORE[1] * 0.32 * str, CORE[2] * 0.32 * str);
        addPixel(frame, Math.round(pointer.x - ox), Math.round(pointer.y - oy), CORE[0] * 0.25 * str, CORE[1] * 0.25 * str, CORE[2] * 0.25 * str);
      }
    },
  };
}
