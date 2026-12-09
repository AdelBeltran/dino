//! Puntos de contacto con otros módulos (prompt del sistema, reunión, mouse, voz, memoria…).
//! Todo lo que la llamada necesita de fuera pasa por aquí, para cambiarlo en un solo sitio.

/// Instrucciones base del asistente (las mismas del chat: `system_prompt()` de Python).
pub fn system_prompt() -> String {
    crate::api::chat::system_prompt(true, true)
}

/// ¿Hay una reunión tomando nota? (mientras tanto la mascota no despierta).
pub fn meeting_active() -> bool {
    crate::api::meeting::active()
}

/// True si user/ pertenece a otro equipo (placa base distinta).
pub fn pc_bound_mismatch() -> bool {
    crate::api::config::pc_bound_mismatch()
}

/// La persona pidió parar / soltar el mouse.
pub fn mouse_stop_requested(text: &str) -> bool {
    crate::tools::quiere_parar(text)
}

/// La mascota anuncia que suelta el mouse mientras lo está usando.
pub fn mouse_release_promised(text: &str) -> bool {
    crate::tools::screen_active() && crate::tools::promete_soltar(text)
}

/// Suelta el mouse si `controlar_pantalla` lo tiene.
pub fn release_mouse() {
    crate::tools::screen_stop();
}

/// Calla cualquier voz que esté sonando en los altavoces del PC.
pub fn silence_speaker() {
    crate::voice::speaker::speaker().silence();
}

/// Voz de la llamada en cascada: PCM 16 bits mono a 24 kHz (lo que reproduce la interfaz).
/// Usa la misma elección de voz que el resto de la app (nube del proveedor, voz local o del sistema).
pub async fn call_speech(text: &str) -> anyhow::Result<Vec<u8>> {
    let clip = crate::voice::synth::synthesize(text, &crate::voice::synth::Source::Auto).await?;
    let raw = super::audio::to_bytes(&clip.pcm);
    Ok(super::audio::resample(&raw, clip.rate.max(1), super::audio::CALL_OUT_RATE))
}

/// Prepara la voz de la llamada (la primera síntesis carga el motor).
pub async fn call_voice_ready() -> bool {
    match call_speech("Hola.").await {
        Ok(pcm) => !pcm.is_empty(),
        Err(e) => {
            tracing::warn!("voz de la llamada: {e}");
            false
        }
    }
}
