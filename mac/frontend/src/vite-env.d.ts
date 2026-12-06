/// <reference types="vite/client" />

interface Window {
  pywebview?: {
    api?: {
      estado?: (info: unknown) => Promise<void>;
      abrir?: () => Promise<void>;
      ultimo?: () => Promise<unknown>;
      forma?: (x: number, y: number, w: number, h: number, scale: number) => Promise<void>;
      cancelar?: () => Promise<void>;
      calmar?: (colgar?: boolean) => Promise<void>;
      silenciar?: (apagado: boolean) => Promise<void>;
      llamar?: () => Promise<void>;
      archivo?: (rutas: string[]) => Promise<boolean>;
      panel?: (alto: number) => Promise<void>;
      agarrar?: () => Promise<void>;
      arrastrar?: () => Promise<void>;
      soltar?: () => Promise<void>;
      nivel?: (who: string, bars: number[]) => Promise<void>;
      estado_pantalla?: () => Promise<{ concedido?: boolean }>;
      pedir_pantalla?: () => Promise<{ concedido?: boolean }>;
      elegir_archivos?: () => Promise<string[] | null>;
      alterado?: () => Promise<void>;
    };
  };
  __lunaIsla?: (info: unknown) => void;
  __lunaActividad?: (kind: "browser" | "copy", nonce: number) => void;
  __lunaNivel?: (who: string, bars: number[]) => void;
  __lunaCancelar?: () => void;
  __lunaMudo?: (apagado?: boolean) => void;
  __lunaLlamar?: () => void;
  __lunaAvisar?: () => void;
  __lunaArchivo?: (rutas: string[]) => void;
  __lunaTareas?: (signal: { t?: number; resalta?: string }) => void;
  __lunaNotas?: (signal: { t?: number; resalta?: string; orden?: string }) => void;
  __lunaNotasCerrar?: () => void;
}
