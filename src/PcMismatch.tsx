import { motion } from "framer-motion";
import { useState } from "react";
import { asLang, type Lang } from "./i18n";

const COPY = {
  es: {
    badge: "Instalado en otro PC",
    title: "Este programa es de otro PC",
    body: "La configuración guardada pertenece a otra computadora. Para usar Dino aquí hace falta volver a configurarlo.",
    accept: "Aceptar y reconfigurar",
    working: "Preparando…",
    fail: "No pude reiniciar la configuración. Inténtalo de nuevo.",
  },
  en: {
    badge: "Installed on another PC",
    title: "This program belongs to another PC",
    body: "The saved setup belongs to a different computer. To use Dino here you need to configure it again.",
    accept: "Accept and reconfigure",
    working: "Preparing…",
    fail: "I could not reset the setup. Please try again.",
  },
  hi: {
    badge: "दूसरे PC पर इंस्टॉल",
    title: "यह प्रोग्राम दूसरे PC का है",
    body: "सहेजा सेटअप किसी और कंप्यूटर का है। यहाँ Dino उपयोग करने के लिए फिर से कॉन्फ़िगर करना होगा।",
    accept: "स्वीकार करें और फिर से सेट करें",
    working: "तैयार हो रहा है…",
    fail: "सेटअप रीसेट नहीं हो सका। फिर कोशिश करें।",
  },
} as const;

function WarningIcon() {
  return (
    <svg className="pc-alert-icon" viewBox="0 0 24 24" aria-hidden="true">
      <path
        fill="currentColor"
        d="M12 2.5c.45 0 .86.24 1.08.63l9.2 16.1c.45.79-.12 1.77-1.08 1.77H2.8c-.96 0-1.53-.98-1.08-1.77l9.2-16.1c.22-.39.63-.63 1.08-.63Zm0 5.2c-.55 0-1 .45-1 1v5.1c0 .55.45 1 1 1s1-.45 1-1V8.7c0-.55-.45-1-1-1Zm0 9.4a1.15 1.15 0 1 0 0-2.3 1.15 1.15 0 0 0 0 2.3Z"
      />
    </svg>
  );
}

function PcIcon() {
  return (
    <svg className="pc-alert-icon soft" viewBox="0 0 24 24" aria-hidden="true">
      <path
        fill="currentColor"
        d="M4 4.75A1.75 1.75 0 0 1 5.75 3h12.5A1.75 1.75 0 0 1 20 4.75v9.5A1.75 1.75 0 0 1 18.25 16H13v2.25h2.5a.75.75 0 0 1 0 1.5h-7a.75.75 0 0 1 0-1.5H11V16H5.75A1.75 1.75 0 0 1 4 14.25v-9.5Zm1.75-.25a.25.25 0 0 0-.25.25v8.5c0 .138.112.25.25.25h12.5a.25.25 0 0 0 .25-.25v-8.5a.25.25 0 0 0-.25-.25H5.75Z"
      />
    </svg>
  );
}

function BlockIcon() {
  return (
    <svg className="pc-alert-icon soft" viewBox="0 0 24 24" aria-hidden="true">
      <path
        fill="currentColor"
        d="M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20Zm0 1.75a8.25 8.25 0 0 1 6.4 13.45L6.8 5.6A8.22 8.22 0 0 1 12 3.75Zm-6.4 3.05 11.6 11.6A8.25 8.25 0 0 1 5.6 6.8Z"
      />
    </svg>
  );
}

export function PcMismatch({
  lang,
  onAccept,
}: {
  lang?: Lang;
  onAccept: () => void | Promise<void>;
}) {
  const t = COPY[asLang(lang)];
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  async function accept() {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      const response = await fetch("/api/inicio/otro-pc", { method: "POST" });
      const data = await response.json().catch(() => ({}));
      if (!response.ok) {
        throw new Error(String(data.detail || data.error || t.fail));
      }
      await onAccept();
    } catch (exc) {
      setError(exc instanceof Error ? exc.message : t.fail);
      setBusy(false);
    }
  }

  return (
    <div className="pc-alert">
      <div className="pc-alert-glow" aria-hidden="true" />
      <div className="pc-alert-grain" aria-hidden="true" />
      <motion.div
        className="pc-alert-card"
        initial={{ opacity: 0, y: 18, filter: "blur(8px)" }}
        animate={{ opacity: 1, y: 0, filter: "blur(0px)" }}
        transition={{ duration: 0.7, ease: [0.22, 1, 0.36, 1] }}
      >
        <motion.div
          className="pc-alert-icons"
          initial={{ opacity: 0, scale: 0.9 }}
          animate={{ opacity: 1, scale: 1 }}
          transition={{ delay: 0.1, duration: 0.45 }}
          aria-hidden="true"
        >
          <PcIcon />
          <WarningIcon />
          <BlockIcon />
        </motion.div>
        <motion.p
          className="pc-alert-badge"
          initial={{ opacity: 0, y: 8 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ delay: 0.2, duration: 0.45 }}
        >
          <WarningIcon />
          <span>{t.badge}</span>
        </motion.p>
        <motion.h1
          initial={{ opacity: 0, y: 10 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ delay: 0.28, duration: 0.55 }}
        >
          {t.title}
        </motion.h1>
        <motion.p
          className="pc-alert-body"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          transition={{ delay: 0.42, duration: 0.55 }}
        >
          {t.body}
        </motion.p>
        <motion.button
          type="button"
          className="pc-alert-action"
          disabled={busy}
          onClick={() => void accept()}
          initial={{ opacity: 0, y: 8 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ delay: 0.55, duration: 0.45 }}
        >
          {busy ? t.working : t.accept}
        </motion.button>
        {error ? (
          <motion.p className="pc-alert-note" initial={{ opacity: 0 }} animate={{ opacity: 1 }}>
            {error}
          </motion.p>
        ) : null}
      </motion.div>
    </div>
  );
}
