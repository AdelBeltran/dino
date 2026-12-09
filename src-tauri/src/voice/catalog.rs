//! Catálogo de voces (TTS) y oídos (STT) locales que corren con sherpa-onnx, más el motor.
//! Todas las URLs y tamaños se comprobaron contra la API de GitHub (`assets[].size`) de las
//! publicaciones `tts-models`, `asr-models`, `vocoder-models` y `v1.13.8` de k2-fsa/sherpa-onnx.

use crate::paths;
use once_cell::sync::Lazy;
use std::path::{Path, PathBuf};

const TTS: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models";
const ASR: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models";
const VOCODER: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/vocoder-models";

/// Un archivo a descargar. Si termina en .tar.bz2 se descomprime en la carpeta del paquete.
#[derive(Clone, Debug)]
pub struct Asset {
    pub url: String,
    pub bytes: u64,
}

impl Asset {
    pub fn file_name(&self) -> String {
        self.url.rsplit('/').next().unwrap_or("archivo").to_string()
    }
    pub fn is_archive(&self) -> bool {
        let n = self.file_name();
        n.ends_with(".tar.bz2") || n.ends_with(".tar.gz") || n.ends_with(".zip")
    }
}

/// Unidad de descarga (una carpeta en disco). Varias voces pueden compartir paquete (Kokoro, Supertonic).
#[derive(Clone, Debug)]
pub struct Package {
    pub key: String,
    pub assets: Vec<Asset>,
}

impl Package {
    pub fn bytes(&self) -> u64 {
        self.assets.iter().map(|a| a.bytes).sum()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Voz,
    Oido,
}

impl Kind {
    pub fn dir(self) -> PathBuf {
        match self {
            Kind::Voz => paths::models_dir().join("voz"),
            Kind::Oido => paths::models_dir().join("oido"),
        }
    }
}

pub const MARKER: &str = ".listo";

pub fn package_dir(kind: Kind, pkg: &Package) -> PathBuf {
    kind.dir().join(&pkg.key)
}

pub fn package_installed(kind: Kind, pkg: &Package) -> bool {
    package_dir(kind, pkg).join(MARKER).is_file()
}

// ------------------------------------------------------------------ motor

pub const ENGINE_VERSION: &str = "1.13.8";

/// Paquete del motor para esta plataforma (sólo bibliotecas: API C + onnxruntime).
pub fn engine_package() -> Option<Package> {
    let base = format!("https://github.com/k2-fsa/sherpa-onnx/releases/download/v{ENGINE_VERSION}/sherpa-onnx-v{ENGINE_VERSION}");
    let (suffix, bytes): (&str, u64) = if cfg!(all(windows, target_arch = "x86_64")) {
        ("win-x64-shared-MT-Release-lib", 8_032_957)
    } else if cfg!(all(windows, target_arch = "aarch64")) {
        ("win-arm64-shared-MT-Release-lib", 7_622_849)
    } else if cfg!(all(windows, target_arch = "x86")) {
        ("win-x86-shared-MT-Release-lib", 6_921_399)
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        ("osx-arm64-shared-lib", 8_773_198)
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        ("osx-x64-shared-lib", 10_014_197)
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        ("linux-x64-shared-lib", 9_816_899)
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        ("linux-aarch64-shared-cpu-lib", 12_595_068)
    } else {
        return None;
    };
    Some(Package { key: format!("sherpa-onnx-{ENGINE_VERSION}"), assets: vec![Asset { url: format!("{base}-{suffix}.tar.bz2"), bytes }] })
}

pub fn engine_dir() -> PathBuf {
    paths::engines_dir().join(format!("sherpa-onnx-{ENGINE_VERSION}"))
}

pub fn engine_installed() -> bool {
    engine_dir().join(MARKER).is_file()
}

// ------------------------------------------------------------------ voces

#[derive(Clone, Debug)]
pub enum TtsSpec {
    /// Piper (VITS + espeak-ng).
    Piper,
    /// Kokoro multilingüe: hablante y idioma de espeak (o léxico inglés).
    Kokoro { sid: i32, lang: &'static str, lexicon: &'static str },
    /// Matcha + vocoder vocos.
    Matcha,
    /// Supertonic 3: hablante; el idioma se elige en cada frase.
    Supertonic { sid: i32 },
}

#[derive(Clone, Debug)]
pub struct Voice {
    pub id: String,
    pub nombre: String,
    /// Código de idioma, p. ej. "es-MX" ("multi" si lee varios).
    pub idioma: String,
    pub idioma_nombre: String,
    /// mujer | hombre | ambos
    pub genero: &'static str,
    pub motor: &'static str,
    pub pkg: Package,
    pub spec: TtsSpec,
    pub recomendada: bool,
}

fn lang_name(code: &str) -> &'static str {
    match code {
        "es-MX" => "Español (México)",
        "es-ES" => "Español (España)",
        "es-AR" => "Español (Argentina)",
        "es" => "Español",
        "en-US" => "Inglés (EE. UU.)",
        "en-GB" => "Inglés (Reino Unido)",
        "hi-IN" | "hi" => "Hindi",
        "pt-BR" => "Portugués (Brasil)",
        "pt-PT" => "Portugués (Portugal)",
        "fr-FR" | "fr" => "Francés",
        "de-DE" => "Alemán",
        "it-IT" | "it" => "Italiano",
        "ca-ES" => "Catalán",
        "ru-RU" => "Ruso",
        "multi" => "Varios idiomas (español, inglés, hindi y 28 más)",
        _ => "Otro",
    }
}

/// (nombre del modelo piper, nombre para mostrar, género, bytes del .tar.bz2)
const PIPER: &[(&str, &str, &str, u64)] = &[
    ("es_MX-claude-high", "Claude", "mujer", 67_207_890),
    ("es_MX-ald-medium", "Ald", "hombre", 67_196_497),
    ("es_AR-daniela-high", "Daniela", "mujer", 115_562_134),
    ("es_ES-davefx-medium", "Davefx", "hombre", 67_184_952),
    ("es_ES-carlfm-x_low", "Carlfm (ligera)", "hombre", 26_520_563),
    ("en_US-amy-medium", "Amy", "mujer", 67_223_746),
    ("en_US-lessac-medium", "Lessac", "mujer", 67_230_653),
    ("en_US-kristin-medium", "Kristin", "mujer", 67_259_230),
    ("en_US-hfc_female-medium", "HFC mujer", "mujer", 67_228_166),
    ("en_US-ryan-medium", "Ryan", "hombre", 67_213_100),
    ("en_US-joe-medium", "Joe", "hombre", 67_169_394),
    ("en_US-hfc_male-medium", "HFC hombre", "hombre", 67_214_049),
    ("en_GB-alba-medium", "Alba", "mujer", 67_212_349),
    ("en_GB-cori-medium", "Cori", "mujer", 67_257_412),
    ("en_GB-alan-medium", "Alan", "hombre", 67_220_121),
    ("en_GB-northern_english_male-medium", "Northern English", "hombre", 67_210_490),
    ("hi_IN-priyamvada-medium", "Priyamvada", "mujer", 67_240_610),
    ("hi_IN-pratham-medium", "Pratham", "hombre", 67_238_438),
    ("hi_IN-rohan-medium", "Rohan", "hombre", 67_221_139),
    ("pt_BR-faber-medium", "Faber", "hombre", 67_183_065),
    ("pt_BR-cadu-medium", "Cadu", "hombre", 67_207_562),
    ("pt_PT-tugao-medium", "Tugão", "hombre", 67_195_014),
    ("fr_FR-siwis-medium", "Siwis", "mujer", 67_207_459),
    ("fr_FR-tom-medium", "Tom", "hombre", 67_202_955),
    ("de_DE-kerstin-low", "Kerstin", "mujer", 67_107_768),
    ("de_DE-ramona-low", "Ramona", "mujer", 67_084_795),
    ("de_DE-thorsten-medium", "Thorsten", "hombre", 67_214_254),
    ("it_IT-paola-medium", "Paola", "mujer", 67_221_173),
    ("it_IT-riccardo-x_low", "Riccardo (ligera)", "hombre", 26_496_614),
    ("ca_ES-upc_ona-medium", "Ona", "mujer", 67_223_188),
    ("ru_RU-irina-medium", "Irina", "mujer", 67_153_308),
    ("ru_RU-dmitri-medium", "Dmitri", "hombre", 67_188_551),
];

/// (hablante, nombre, género, idioma mostrado, idioma espeak, léxico)
const KOKORO: &[(i32, &str, &str, &str, &str, &str)] = &[
    (28, "Dora", "mujer", "es", "es", ""),
    (29, "Alex", "hombre", "es", "es", ""),
    (3, "Heart", "mujer", "en-US", "", "lexicon-us-en.txt"),
    (2, "Bella", "mujer", "en-US", "", "lexicon-us-en.txt"),
    (6, "Nicole", "mujer", "en-US", "", "lexicon-us-en.txt"),
    (16, "Michael", "hombre", "en-US", "", "lexicon-us-en.txt"),
    (11, "Adam", "hombre", "en-US", "", "lexicon-us-en.txt"),
    (18, "Puck", "hombre", "en-US", "", "lexicon-us-en.txt"),
    (21, "Emma", "mujer", "en-GB", "", "lexicon-gb-en.txt"),
    (22, "Isabella", "mujer", "en-GB", "", "lexicon-gb-en.txt"),
    (26, "George", "hombre", "en-GB", "", "lexicon-gb-en.txt"),
    (25, "Fable", "hombre", "en-GB", "", "lexicon-gb-en.txt"),
    (31, "Alpha", "mujer", "hi", "hi", ""),
    (32, "Beta", "mujer", "hi", "hi", ""),
    (33, "Omega", "hombre", "hi", "hi", ""),
    (34, "Psi", "hombre", "hi", "hi", ""),
    (30, "Siwis", "mujer", "fr", "fr", ""),
    (35, "Sara", "mujer", "it", "it", ""),
    (36, "Nicola", "hombre", "it", "it", ""),
    (42, "Dora", "mujer", "pt-BR", "pt-br", ""),
    (43, "Alex", "hombre", "pt-BR", "pt-br", ""),
];

/// Voces de Supertonic 3 dentro de voice.bin (orden alfabético de los estilos: F1..F5, M1..M5).
const SUPERTONIC: &[(i32, &str, &str)] = &[
    (0, "F1", "mujer"),
    (1, "F2", "mujer"),
    (2, "F3", "mujer"),
    (3, "F4", "mujer"),
    (4, "F5", "mujer"),
    (5, "M1", "hombre"),
    (6, "M2", "hombre"),
    (7, "M3", "hombre"),
    (8, "M4", "hombre"),
    (9, "M5", "hombre"),
];

pub const DEFAULT_VOICE: &str = "supertonic-f1";

pub static VOICES: Lazy<Vec<Voice>> = Lazy::new(|| {
    let mut out = Vec::new();
    let supertonic = Package {
        key: "supertonic-3".into(),
        assets: vec![Asset { url: format!("{TTS}/sherpa-onnx-supertonic-3-tts-int8-2026-05-11.tar.bz2"), bytes: 128_774_318 }],
    };
    for (sid, name, genero) in SUPERTONIC {
        out.push(Voice {
            id: format!("supertonic-{}", name.to_lowercase()),
            nombre: format!("Supertonic 3 · {name}"),
            idioma: "multi".into(),
            idioma_nombre: lang_name("multi").into(),
            genero,
            motor: "supertonic",
            pkg: supertonic.clone(),
            spec: TtsSpec::Supertonic { sid: *sid },
            recomendada: *sid == 0 || *sid == 5,
        });
    }
    let kokoro = Package {
        key: "kokoro-multi-lang-v1_0".into(),
        assets: vec![Asset { url: format!("{TTS}/kokoro-int8-multi-lang-v1_0.tar.bz2"), bytes: 132_353_410 }],
    };
    for (sid, name, genero, idioma, lang, lexicon) in KOKORO {
        out.push(Voice {
            id: format!("kokoro-{}-{}", idioma.to_lowercase(), name.to_lowercase()),
            nombre: format!("Kokoro · {name}"),
            idioma: idioma.to_string(),
            idioma_nombre: lang_name(idioma).into(),
            genero,
            motor: "kokoro",
            pkg: kokoro.clone(),
            spec: TtsSpec::Kokoro { sid: *sid, lang, lexicon },
            recomendada: false,
        });
    }
    for (stem, name, genero, bytes) in PIPER {
        let code = stem.split('-').next().unwrap_or("").replace('_', "-");
        out.push(Voice {
            id: format!("piper-{stem}"),
            nombre: format!("Piper · {name}"),
            idioma_nombre: lang_name(&code).into(),
            idioma: code,
            genero,
            motor: "piper",
            pkg: Package { key: format!("piper-{stem}"), assets: vec![Asset { url: format!("{TTS}/vits-piper-{stem}.tar.bz2"), bytes: *bytes }] },
            spec: TtsSpec::Piper,
            recomendada: *stem == "es_MX-claude-high",
        });
    }
    out.push(Voice {
        id: "matcha-en_us-ljspeech".into(),
        nombre: "Matcha · LJSpeech".into(),
        idioma: "en-US".into(),
        idioma_nombre: lang_name("en-US").into(),
        genero: "mujer",
        motor: "matcha",
        pkg: Package {
            key: "matcha-en_US-ljspeech".into(),
            assets: vec![
                Asset { url: format!("{TTS}/matcha-icefall-en_US-ljspeech.tar.bz2"), bytes: 76_764_067 },
                Asset { url: format!("{VOCODER}/vocos-22khz-univ.onnx"), bytes: 53_884_024 },
            ],
        },
        spec: TtsSpec::Matcha,
        recomendada: false,
    });
    out
});

/// Busca una voz por id (acepta los nombres antiguos de Piper, p. ej. "es_MX-claude-high").
pub fn voice(id: &str) -> Option<&'static Voice> {
    let id = id.trim();
    if id.is_empty() {
        return None;
    }
    VOICES.iter().find(|v| v.id == id).or_else(|| {
        let legacy = format!("piper-{id}");
        VOICES.iter().find(|v| v.id == legacy)
    })
}

// ------------------------------------------------------------------ oídos

#[derive(Clone, Debug)]
pub enum AsrSpec {
    Whisper { prefix: &'static str },
    SenseVoice,
    NemoTransducer,
    Canary,
    Moonshine,
    Qwen3,
}

#[derive(Clone, Debug)]
pub struct Ear {
    pub id: String,
    pub nombre: String,
    pub idiomas: Vec<&'static str>,
    pub motor: &'static str,
    pub pkg: Package,
    pub spec: AsrSpec,
    pub recomendado: bool,
}

pub const DEFAULT_EAR: &str = "qwen3-asr-0.6b";

const WHISPER_LANGS: &[&str] = &["multi", "es", "en", "hi", "pt", "fr", "de", "it", "ja", "zh", "ru", "ko", "ar"];
const EURO_LANGS: &[&str] = &[
    "es", "en", "fr", "de", "it", "pt", "nl", "pl", "ru", "uk", "ro", "cs", "sk", "sv", "da", "fi", "el", "hu", "bg", "hr", "et",
    "lt", "lv", "mt", "sl",
];

pub static EARS: Lazy<Vec<Ear>> = Lazy::new(|| {
    let pkg = |key: &str, bytes: u64| Package { key: key.into(), assets: vec![Asset { url: format!("{ASR}/{key}.tar.bz2"), bytes }] };
    let mut out = vec![Ear {
        id: "qwen3-asr-0.6b".into(),
        nombre: "Qwen3-ASR 0.6B".into(),
        idiomas: vec!["multi", "es", "en", "hi", "pt", "fr", "de", "it", "ja", "zh", "ko", "ar", "ru"],
        motor: "qwen3-asr",
        pkg: pkg("sherpa-onnx-qwen3-asr-0.6B-int8-2026-03-25", 878_702_423),
        spec: AsrSpec::Qwen3,
        recomendado: true,
    }];
    for (prefix, name, bytes) in [
        ("tiny", "Whisper Tiny", 116_204_861u64),
        ("base", "Whisper Base", 207_557_382),
        ("small", "Whisper Small", 639_387_718),
        ("medium", "Whisper Medium", 1_931_372_882),
        ("turbo", "Whisper Large v3 Turbo", 563_790_207),
    ] {
        out.push(Ear {
            id: format!("whisper-{prefix}"),
            nombre: name.into(),
            idiomas: WHISPER_LANGS.to_vec(),
            motor: "whisper",
            pkg: pkg(&format!("sherpa-onnx-whisper-{prefix}"), bytes),
            spec: AsrSpec::Whisper { prefix },
            recomendado: false,
        });
    }
    out.push(Ear {
        id: "parakeet-tdt-0.6b-v3".into(),
        nombre: "Parakeet TDT 0.6B v3".into(),
        idiomas: EURO_LANGS.to_vec(),
        motor: "nemo-transducer",
        pkg: pkg("sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8", 487_211_443),
        spec: AsrSpec::NemoTransducer,
        recomendado: false,
    });
    out.push(Ear {
        id: "canary-180m-flash".into(),
        nombre: "Canary 180M Flash".into(),
        idiomas: vec!["es", "en", "de", "fr"],
        motor: "canary",
        pkg: pkg("sherpa-onnx-nemo-canary-180m-flash-en-es-de-fr-int8", 153_692_328),
        spec: AsrSpec::Canary,
        recomendado: false,
    });
    out.push(Ear {
        id: "fastconformer-es".into(),
        nombre: "NeMo FastConformer (español)".into(),
        idiomas: vec!["es"],
        motor: "nemo-transducer",
        pkg: pkg("sherpa-onnx-nemo-fast-conformer-transducer-es-1424-int8", 107_246_685),
        spec: AsrSpec::NemoTransducer,
        recomendado: false,
    });
    out.push(Ear {
        id: "moonshine-base-es".into(),
        nombre: "Moonshine Base (español)".into(),
        idiomas: vec!["es"],
        motor: "moonshine",
        pkg: pkg("sherpa-onnx-moonshine-base-es-quantized-2026-02-27", 50_846_902),
        spec: AsrSpec::Moonshine,
        recomendado: false,
    });
    out.push(Ear {
        id: "moonshine-base-en".into(),
        nombre: "Moonshine Base (inglés)".into(),
        idiomas: vec!["en"],
        motor: "moonshine",
        pkg: pkg("sherpa-onnx-moonshine-base-en-quantized-2026-02-27", 111_266_225),
        spec: AsrSpec::Moonshine,
        recomendado: false,
    });
    out.push(Ear {
        id: "moonshine-tiny-en".into(),
        nombre: "Moonshine Tiny (inglés)".into(),
        idiomas: vec!["en"],
        motor: "moonshine",
        pkg: pkg("sherpa-onnx-moonshine-tiny-en-quantized-2026-02-27", 29_858_559),
        spec: AsrSpec::Moonshine,
        recomendado: false,
    });
    out.push(Ear {
        id: "sensevoice".into(),
        nombre: "SenseVoice".into(),
        idiomas: vec!["zh", "en", "ja", "ko", "yue"],
        motor: "sense-voice",
        pkg: pkg("sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2025-09-09", 165_783_878),
        spec: AsrSpec::SenseVoice,
        recomendado: false,
    });
    out
});

pub fn ear(id: &str) -> Option<&'static Ear> {
    let id = id.trim();
    if id.is_empty() {
        return None;
    }
    // Ids antiguos ("tiny", "small"…) → Whisper.
    EARS.iter().find(|e| e.id == id).or_else(|| {
        let legacy = format!("whisper-{id}");
        EARS.iter().find(|e| e.id == legacy)
    })
}

// ------------------------------------------------------------------ archivos

/// Busca un archivo por nombre exacto dentro de una carpeta (recursivo).
pub fn find(root: &Path, name: &str) -> Option<PathBuf> {
    crate::download::find_file(root, name)
}

/// Busca el primer archivo que cumpla `pred` (recursivo, orden estable).
pub fn find_by(root: &Path, pred: impl Fn(&str) -> bool) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file() && pred(&e.file_name().to_string_lossy()))
        .map(|e| e.into_path())
        .collect();
    found.sort();
    found.into_iter().next()
}

pub fn find_dir(root: &Path, name: &str) -> Option<PathBuf> {
    walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(|e| e.ok())
        .find(|e| e.file_type().is_dir() && e.file_name().to_string_lossy() == name)
        .map(|e| e.into_path())
}

/// Borra lo que no se usa tras descomprimir (audios de prueba, pesos fp32 de Whisper).
pub fn prune(root: &Path) {
    let mut doomed: Vec<PathBuf> = Vec::new();
    for e in walkdir::WalkDir::new(root).into_iter().filter_map(|e| e.ok()) {
        let name = e.file_name().to_string_lossy().to_string();
        if e.file_type().is_dir() && name == "test_wavs" {
            doomed.push(e.into_path());
        } else if e.file_type().is_file()
            && (name.ends_with("-encoder.onnx") || name.ends_with("-decoder.onnx"))
            && !name.contains(".int8.")
            && e.path().parent().map(|p| p.to_string_lossy().contains("whisper")).unwrap_or(false)
        {
            doomed.push(e.into_path());
        }
    }
    for p in doomed {
        if p.is_dir() {
            let _ = std::fs::remove_dir_all(&p);
        } else {
            let _ = std::fs::remove_file(&p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_consistent() {
        assert!(VOICES.len() >= 25);
        assert!(voice(DEFAULT_VOICE).is_some());
        assert!(ear(DEFAULT_EAR).is_some());
        let mut ids: Vec<&str> = VOICES.iter().map(|v| v.id.as_str()).collect();
        ids.sort();
        let n = ids.len();
        ids.dedup();
        assert_eq!(n, ids.len(), "ids repetidos");
        assert!(VOICES.iter().any(|v| v.idioma.starts_with("es") && v.genero == "mujer"));
        assert!(VOICES.iter().any(|v| v.idioma.starts_with("es") && v.genero == "hombre"));
        assert!(VOICES.iter().all(|v| v.pkg.bytes() > 1_000_000));
        assert_eq!(voice("es_MX-claude-high").map(|v| v.id.as_str()), Some("piper-es_MX-claude-high"));
        assert_eq!(ear("small").map(|e| e.id.as_str()), Some("whisper-small"));
        assert!(engine_package().is_some());
    }
}
