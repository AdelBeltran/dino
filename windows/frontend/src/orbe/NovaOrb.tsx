import { useEffect, useRef } from "react";
import { OrbEngine, type OrbState } from "./OrbEngine";
import { onNovaLevel } from "./novaLevel";

export default function NovaOrb({ state, compact = false, core = false, pulse = 0 }: { state: OrbState; compact?: boolean; core?: boolean; pulse?: number }) {
  const host = useRef<HTMLDivElement>(null);
  const engine = useRef<OrbEngine | null>(null);

  useEffect(() => {
    const el = host.current;
    if (!el) return;
    const orb = new OrbEngine(el, { compact, core });
    engine.current = orb;
    const stop = onNovaLevel((value) => orb.setLevel(value));
    return () => {
      stop();
      engine.current = null;
      orb.dispose();
    };
  }, [compact, core]);

  useEffect(() => {
    engine.current?.setState(state);
  }, [state, compact]);

  useEffect(() => {
    if (pulse) engine.current?.boost(1);
  }, [pulse]);

  return <div ref={host} className="nova-orb" />;
}
