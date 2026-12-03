export type MascotId = "luna" | "dino" | "panter" | "atlas";

export type MascotInfo = {
  id: MascotId;
  name: string;
  ready: boolean;
};

export const MASCOTS: MascotInfo[] = [
  { id: "dino", name: "Dino", ready: true },
  { id: "luna", name: "Luna", ready: true },
  { id: "panter", name: "Panter", ready: true },
  { id: "atlas", name: "Atlas", ready: true },
];

export function asMascot(value: unknown): MascotId {
  if (value === "nova") return "atlas";
  return value === "luna" || value === "panter" || value === "atlas" ? value : "dino";
}

export function nameOf(id: MascotId) {
  return MASCOTS.find((item) => item.id === id)?.name ?? "Dino";
}
