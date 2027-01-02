import { useEffect, useMemo, useRef, useState } from "react";

import { costOf, defaultShape, type Shape } from "./lib/hebras/engine.ts";
import type { Mask, Motion, StageHandle } from "./stage.ts";

const nf = new Intl.NumberFormat("es");

type Preset = { id: string; label: string; patch: Partial<Shape> };

const PRESETS: Preset[] = [
  {
    id: "esponjado",
    label: "Esponjado",
    patch: { fluff: 0.92, curl: 0.22, gravity: 0.34, length: 0.5, spread: 0.9, clumpTight: 0.4 },
  },
  {
    id: "fino",
    label: "Fino",
    patch: { fluff: 0.48, curl: 0.12, gravity: 0.7, length: 0.84, spread: 0.36, clumpTight: 0.78 },
  },
  {
    id: "rizo",
    label: "Rizo",
    patch: { fluff: 0.7, curl: 0.95, gravity: 0.4, length: 0.58, spread: 0.58, clumpTight: 0.48 },
  },
];

const POPULATIONS = [100_000, 1_000_000, 10_000_000];

export function Studio() {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const stageRef = useRef<StageHandle | null>(null);
  const [ready, setReady] = useState(false);
  const [shape, setShape] = useState<Shape>({
    ...defaultShape,
    guides: 96,
    clumps: 12,
    strands: 5200,
    fluff: 0.9,
    curl: 0.2,
    gravity: 0.78,
    spread: 0.62,
    clumpTight: 0.55,
    length: 0.52,
  });
  const [motion, setMotion] = useState<Motion>({
    bend: 0.16,
    wind: 0.28,
    windFreq: 0.32,
    stiffness: 0.18,
    groupLock: 0.88,
  });
  const [mask, setMask] = useState<Mask>({ under: true, awn: true, fly: true });
  const [guidesOn, setGuidesOn] = useState(false);
  const [population, setPopulation] = useState(1_000_000);
  const [preset, setPreset] = useState("esponjado");

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    let dead = false;
    let handle: StageHandle | null = null;
    void import("./stage.ts").then((mod) => {
      if (dead || !canvasRef.current) return;
      handle = mod.mount(canvasRef.current, { onReady: () => setReady(true) });
      stageRef.current = handle;
      handle.setBake(shape, mask);
      handle.setMotion(motion);
      handle.setGuides(guidesOn);
    });
    return () => {
      dead = true;
      handle?.dispose();
      stageRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    stageRef.current?.setBake(shape, mask);
  }, [shape, mask]);

  useEffect(() => {
    stageRef.current?.setMotion(motion);
  }, [motion]);

  useEffect(() => {
    stageRef.current?.setGuides(guidesOn);
  }, [guidesOn]);

  const cost = useMemo(() => costOf(population, shape.guides), [population, shape.guides]);

  function patch(p: Partial<Shape>) {
    setShape((s) => ({ ...s, ...p }));
  }

  return (
    <main className="relative h-dvh overflow-hidden bg-bg text-fg">
      <canvas
        ref={canvasRef}
        className="absolute inset-0 h-full w-full touch-none"
        aria-label="Groom capilar"
      />
      <div className="pointer-events-none absolute inset-0 flex flex-col">
        <header className="pointer-events-auto flex items-start justify-between gap-3 px-4 pt-3">
          <div>
            <h1 className="font-display text-2xl leading-none tracking-tight">Hebras</h1>
            <p className="mt-1 max-w-56 text-xs leading-snug text-muted">
              Guias que se mueven. El millon se interpola.
            </p>
          </div>
          <dl className="rounded-xl border border-line bg-surface px-3 py-1.5 text-right">
            <dt className="text-[10px] uppercase tracking-widest text-muted">Simulacion</dt>
            <dd className="font-display text-base leading-tight">O(G*C)</dd>
            <dd className="text-[10px] text-muted">
              {nf.format(shape.guides)} x 6
            </dd>
          </dl>
        </header>

        {!ready && <p className="pointer-events-none px-4 pt-4 text-sm text-muted">Tejiendo las guias...</p>}

        <div className="mt-auto pointer-events-auto max-h-[58dvh] overflow-y-auto rounded-t-2xl border-t border-line bg-surface px-4 pt-3 pb-4">
          <div className="mb-3 flex gap-2">
            {PRESETS.map((item) => (
              <button
                key={item.id}
                type="button"
                aria-pressed={preset === item.id}
                onClick={() => {
                  setPreset(item.id);
                  patch(item.patch);
                }}
                className={
                  "min-h-10 flex-1 rounded-full border px-3 text-xs " +
                  (preset === item.id
                    ? "border-brass bg-brass text-brass-ink"
                    : "border-line bg-bg text-fg")
                }
              >
                {item.label}
              </button>
            ))}
          </div>

          <div className="grid grid-cols-2 gap-x-4 gap-y-0">
            <Slider
              label="Esponjado"
              min={0}
              max={1.2}
              step={0.01}
              value={shape.fluff}
              onChange={(v) => patch({ fluff: v })}
            />
            <Slider
              label="Rizo"
              min={0}
              max={1.2}
              step={0.01}
              value={shape.curl}
              onChange={(v) => patch({ curl: v })}
            />
            <Slider
              label="Viento"
              min={0}
              max={1}
              step={0.01}
              value={motion.wind}
              onChange={(v) => setMotion((m) => ({ ...m, wind: v }))}
            />
            <Slider
              label="Cierre de grupo"
              min={0}
              max={1}
              step={0.01}
              value={motion.groupLock}
              onChange={(v) => setMotion((m) => ({ ...m, groupLock: v }))}
            />
          </div>

          <div className="mt-2 flex flex-wrap gap-1.5">
            <Toggle
              on={mask.under}
              label="Subpelo"
              onClick={() => setMask((m) => ({ ...m, under: !m.under }))}
            />
            <Toggle
              on={mask.awn}
              label="Cubierta"
              onClick={() => setMask((m) => ({ ...m, awn: !m.awn }))}
            />
            <Toggle
              on={mask.fly}
              label="Sueltos"
              onClick={() => setMask((m) => ({ ...m, fly: !m.fly }))}
            />
            <Toggle on={guidesOn} label="Guias" onClick={() => setGuidesOn((v) => !v)} />
          </div>

          <p className="mt-2 text-xs leading-relaxed text-muted">
            Poblacion {nf.format(population)} · {nf.format(cost.bytesPerStrand)} B cada una ·{" "}
            {mb(cost.instanceBytes)} en tabla. En pantalla solo {nf.format(shape.strands)} cintas. El
            viento no recorre las hebras.
          </p>

          <div className="mt-2 flex gap-2">
            {POPULATIONS.map((n) => (
              <button
                key={n}
                type="button"
                aria-pressed={population === n}
                onClick={() => setPopulation(n)}
                className={
                  "min-h-10 flex-1 rounded-full border text-xs " +
                  (population === n ? "border-brass text-brass" : "border-line text-muted")
                }
              >
                {n >= 1_000_000 ? `${n / 1_000_000} M` : "100 mil"}
              </button>
            ))}
          </div>

          <details className="mt-3">
            <summary className="min-h-10 cursor-pointer text-xs text-fg">Forma y metodo</summary>
            <div className="grid grid-cols-2 gap-x-4 pt-1">
              <Slider
                label="Gravedad"
                min={0}
                max={1.3}
                step={0.01}
                value={shape.gravity}
                onChange={(v) => patch({ gravity: v })}
              />
              <Slider
                label="Longitud"
                min={0.28}
                max={1.05}
                step={0.01}
                value={shape.length}
                onChange={(v) => patch({ length: v })}
              />
              <Slider
                label="Apertura"
                min={0.05}
                max={1.2}
                step={0.01}
                value={shape.spread}
                onChange={(v) => patch({ spread: v })}
              />
              <Slider
                label="Rigidez"
                min={0}
                max={1}
                step={0.01}
                value={motion.stiffness}
                onChange={(v) => setMotion((m) => ({ ...m, stiffness: v }))}
              />
              <Slider
                label="Guias"
                min={32}
                max={180}
                step={1}
                value={shape.guides}
                onChange={(v) => patch({ guides: Math.round(v) })}
              />
              <Slider
                label="Cintas"
                min={800}
                max={6000}
                step={100}
                value={shape.strands}
                onChange={(v) => patch({ strands: Math.round(v) })}
              />
            </div>
            <p className="pt-2 text-xs leading-relaxed text-muted">
              El cine no peina pelo a pelo: unas pocas curvas se mueven y el resto se interpola. El
              visor usa el mismo motor que el export: las guias, el muestreo y la tabla de alias son
              los del core, no una copia aproximada.
            </p>
          </details>
        </div>
      </div>
    </main>
  );
}

function mb(bytes: number): string {
  if (bytes >= 1_000_000_000) return `${(bytes / 1_000_000_000).toFixed(1)} GB`;
  if (bytes >= 1_000_000) return `${Math.round(bytes / 1_000_000)} MB`;
  return `${Math.round(bytes / 1000)} KB`;
}

function Slider({
  label,
  value,
  min,
  max,
  step,
  onChange,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  step: number;
  onChange: (v: number) => void;
}) {
  return (
    <label className="block py-0.5">
      <span className="flex items-baseline justify-between text-[11px] text-muted">
        <span>{label}</span>
        <span className="text-fg">{trim(value)}</span>
      </span>
      <input
        className="range"
        type="range"
        min={min}
        max={max}
        step={step}
        value={value}
        aria-label={label}
        onChange={(e) => onChange(Number(e.target.value))}
      />
    </label>
  );
}

function trim(v: number): string {
  if (Number.isInteger(v) || v >= 40) return nf.format(Math.round(v));
  return v.toFixed(2);
}

function Toggle({ on, label, onClick }: { on: boolean; label: string; onClick: () => void }) {
  return (
    <button
      type="button"
      aria-pressed={on}
      onClick={onClick}
      className={
        "min-h-9 rounded-full border px-3 text-xs " +
        (on ? "border-brass bg-bg text-fg" : "border-line bg-bg text-muted")
      }
    >
      {label}
    </button>
  );
}
