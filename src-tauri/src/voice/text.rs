//! Limpieza del texto antes de leerlo en voz alta, corte en frases e idioma de cada frase.

use once_cell::sync::Lazy;
use regex::Regex;

macro_rules! re {
    ($name:ident, $pat:expr) => {
        static $name: Lazy<Regex> = Lazy::new(|| Regex::new($pat).expect("regex"));
    };
}

re!(SCRIPT, r"(?is)<script\b[^>]*>.*?</script>");
re!(STYLE, r"(?is)<style\b[^>]*>.*?</style>");
re!(FENCE, r"(?s)```.*?```");
re!(MD_LINK, r"\[([^\]]+)\]\((https?://[^)\s]+)\)");
re!(BR, r"(?i)<br\s*/?>");
re!(BLOCK_END, r"(?i)</(p|div|h[1-6]|li|tr|blockquote|table)>");
re!(TAG, r"(?i)<[^>]+>");
re!(OPEN_TAG, r"<[^>]*$");
re!(URL, r"https?://\S+");
re!(MARKS, r"[*`#_>|~\[\]]+");
re!(SPACE_PUNCT, r"\s+([.,;:!?…])");
re!(SPACES, r"\s+");
re!(DOTS, r"(?:\.\s*){2,}");
re!(DEVANAGARI, r"[ऀ-ॿ]");
re!(SPANISH_MARKS, r"(?i)[ñáéíóúü¿¡]");
re!(WORD, r"[a-zA-Z']+");

/// Texto para leer en voz alta: sin etiquetas HTML, sin enlaces y sin markdown.
pub fn speech_plain(text: &str) -> String {
    let t = SCRIPT.replace_all(text, " ");
    let t = STYLE.replace_all(&t, " ");
    let t = FENCE.replace_all(&t, " ");
    let t = MD_LINK.replace_all(&t, "$1");
    let t = BR.replace_all(&t, ". ");
    let t = BLOCK_END.replace_all(&t, ". ");
    let t = TAG.replace_all(&t, " ");
    let t = OPEN_TAG.replace_all(&t, " ");
    let t = html_escape::decode_html_entities(&t).into_owned();
    let t = URL.replace_all(&t, " ");
    let t = MARKS.replace_all(&t, " ");
    let t = SPACE_PUNCT.replace_all(&t, "$1");
    let t = SPACES.replace_all(&t, " ");
    let t = DOTS.replace_all(t.trim(), ". ");
    t.trim().to_string()
}

/// Lo que se lee de un trozo del chat (máximo 180 caracteres, como en la versión Python).
pub fn spoken_text(text: &str) -> String {
    speech_plain(text).chars().take(180).collect::<String>().trim().to_string()
}

fn is_end(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '…' | '।' | '॥')
}

/// Corta un texto largo en frases de como mucho `max` caracteres (se juntan las cortas), para
/// sintetizar la siguiente mientras suena la anterior.
pub fn split_sentences(text: &str, max: usize) -> Vec<String> {
    let mut raw: Vec<String> = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = text.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c == '\n' {
            if !cur.trim().is_empty() {
                raw.push(cur.trim().to_string());
            }
            cur.clear();
            continue;
        }
        cur.push(c);
        let next = chars.get(i + 1).copied();
        if is_end(c) && (next.map(|n| n.is_whitespace()).unwrap_or(true) || matches!(c, '।' | '॥')) && !next.map(is_end).unwrap_or(false) {
            if !cur.trim().is_empty() {
                raw.push(cur.trim().to_string());
            }
            cur.clear();
        }
    }
    if !cur.trim().is_empty() {
        raw.push(cur.trim().to_string());
    }
    // Las frases demasiado largas se parten por comas y luego por espacios.
    let mut pieces: Vec<String> = Vec::new();
    for s in raw {
        if s.chars().count() <= max {
            pieces.push(s);
            continue;
        }
        let mut part = String::new();
        for word in s.split_whitespace() {
            let would = part.chars().count() + word.chars().count() + 1;
            if would > max && !part.is_empty() {
                pieces.push(part.trim().to_string());
                part.clear();
            }
            part.push_str(word);
            part.push(' ');
            if word.ends_with([',', ';', ':']) && part.chars().count() > max / 2 {
                pieces.push(part.trim().to_string());
                part.clear();
            }
        }
        if !part.trim().is_empty() {
            pieces.push(part.trim().to_string());
        }
    }
    // Junta las muy cortas con la siguiente (menos pausas), sin pasar de `max`.
    let mut out: Vec<String> = Vec::new();
    for p in pieces {
        if let Some(last) = out.last_mut() {
            if last.chars().count() < 12 && last.chars().count() + p.chars().count() < max {
                last.push(' ');
                last.push_str(&p);
                continue;
            }
        }
        out.push(p);
    }
    out
}

const ES_WORDS: &[&str] = &[
    "el", "la", "los", "las", "de", "del", "que", "y", "en", "un", "una", "es", "por", "para", "con", "no", "se", "lo", "su", "al",
    "como", "pero", "sí", "si", "ya", "muy", "más", "tu", "te", "mi", "me", "hola", "gracias", "bueno", "claro", "listo", "tienes",
    "puedo", "quieres", "esta", "este", "eso", "hay", "son",
];
const EN_WORDS: &[&str] = &[
    "the", "and", "is", "are", "you", "your", "to", "of", "it", "that", "this", "for", "with", "on", "in", "i", "i'm", "a", "an",
    "be", "have", "has", "do", "don't", "can", "will", "what", "how", "hello", "hi", "yes", "okay", "sure", "thanks", "please",
    "here", "there", "my", "me", "we", "they", "was", "not",
];

/// Idioma de una frase: hindi si tiene devanagari; si no, español o inglés por sus palabras.
pub fn sentence_language(text: &str, default: &str) -> String {
    if DEVANAGARI.is_match(text) {
        return "hi".into();
    }
    let words: Vec<String> = WORD.find_iter(text).map(|m| m.as_str().to_lowercase()).collect();
    let spanish = words.iter().filter(|w| ES_WORDS.contains(&w.as_str())).count() + 2 * SPANISH_MARKS.find_iter(text).count();
    let english = words.iter().filter(|w| EN_WORDS.contains(&w.as_str())).count();
    if spanish > english {
        return "es".into();
    }
    if english > spanish {
        return "en".into();
    }
    if default == "hi" { "en".into() } else { default.to_string() }
}

/// Número de palabras latinas (para decidir si una frase "cuenta" al recordar el idioma).
pub fn latin_words(text: &str) -> usize {
    WORD.find_iter(text).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_strips_markup() {
        let t = speech_plain("<p>Hola <b>mundo</b></p><script>x()</script> mira [esto](https://a.com) y https://b.com **ya**");
        assert_eq!(t, "Hola mundo. mira esto y ya");
        assert_eq!(speech_plain("Uno...  dos &amp; tres"), "Uno. dos & tres");
        assert_eq!(speech_plain("```code```Fin ."), "Fin.");
    }

    #[test]
    fn spoken_is_clipped() {
        assert_eq!(spoken_text(&"a".repeat(400)).chars().count(), 180);
    }

    #[test]
    fn splits_sentences() {
        let s = split_sentences("Hola. ¿Cómo estás? Bien, gracias por preguntar cómo me encuentro hoy.\nOtra línea", 200);
        assert_eq!(s, vec!["Hola. ¿Cómo estás?", "Bien, gracias por preguntar cómo me encuentro hoy.", "Otra línea"]);
        let long = "palabra ".repeat(100);
        assert!(split_sentences(&long, 60).iter().all(|p| p.chars().count() <= 60));
        assert_eq!(split_sentences("El 3.5 es un número.", 100), vec!["El 3.5 es un número."]);
    }

    #[test]
    fn detects_language() {
        assert_eq!(sentence_language("Hola, ¿cómo estás?", "en"), "es");
        assert_eq!(sentence_language("How are you doing with the work?", "es"), "en");
        assert_eq!(sentence_language("नमस्ते दोस्त", "es"), "hi");
        assert_eq!(sentence_language("Ok", "hi"), "en");
    }
}
