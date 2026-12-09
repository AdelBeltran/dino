//! Turno de chat (SSE) y rutas de charla: `/api/chat`, `/api/parar`, `/api/adjuntar`,
//! `/api/chats`, `/api/chats/{id}`, `/api/mostrar`. Port de run_turn/run_openai_turn/close_events,
//! system_prompt y compañía de server.py. El bucle de herramientas es el mismo para todos los
//! proveedores (`providers::Session`).

use crate::error::{ApiError, ApiResult};
use crate::events::{self, DesktopEvent};
use crate::memory::{self, Message, CHAT_ID_RE};
use crate::providers::{self, Finish, ProviderError, Role, ToolResult, Turn, MAX_STEPS};
use crate::state::AppState;
use crate::{paths, settings, tools};
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Multipart, Path};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::{Stream, StreamExt};
use once_cell::sync::Lazy;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::convert::Infallible;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub fn router() -> Router<AppState> {
    // `api::on_startup` no llama a `chat::on_startup`; el registro va aquí, que corre al arrancar.
    register_warmers();
    Router::new()
        .route("/api/chat", post(chat))
        .route("/api/parar", post(parar))
        .route("/api/adjuntar", post(adjuntar).layer(DefaultBodyLimit::disable()))
        .route("/api/chats", get(get_chats))
        .route("/api/chats/{chat_id}", get(get_chat))
        .route("/api/mostrar", post(mostrar))
}

pub fn on_startup(_state: AppState) {
    register_warmers();
}

fn register_warmers() {
    // El motor local calienta su caché con las instrucciones reales del chat y de la llamada.
    crate::api::local_llm::set_warm_payloads(Some(warm_chat_payload), Some(warm_call_payload));
}

fn warm_payload(voice: bool) -> Value {
    let mut system = system_prompt(false, false);
    system.push_str(&LOCAL_NOTE);
    if voice {
        system.push_str(LOCAL_VOICE_NOTE);
    }
    let turns = vec![Turn { role: Role::User, text: ".".into() }];
    json!({
        "messages": providers::openai::history(&system, &turns),
        "tools": providers::openai::tools_json(&tool_set(true, voice)),
    })
}

fn warm_chat_payload() -> Value {
    warm_payload(false)
}

fn warm_call_payload() -> Value {
    warm_payload(true)
}

// ---------------------------------------------------------------- prompt del sistema

const SYSTEM: &str = r#"Eres Luma, el asistente que vive en el PC Windows de esta persona.
Habla y escribe siempre en el mismo idioma de la persona. Si te habla en español, responde en español. Si te habla en inglés, responde en inglés. Si te habla en hindi, responde en hindi con letras devanagari. Si cambia de idioma, cambia tú también. Sé cercano y breve.
No escribas tu razonamiento ni un borrador. La respuesta es solo el texto final que la persona debe ver.

Tienes estas herramientas: run_powershell, buscar_internet, controlar_pantalla, ver_camara, leer_archivo, escribir_archivo, editar_archivo, buscar_archivos, analizar_archivo, gestionar_tareas, gestionar_temporizador, gestionar_notas, tomar_nota_reunion, guardar_memoria e ir_a_isla.
gestionar_temporizador es una habilidad fija: un temporizador (cuenta regresiva) o un cronómetro, solo uno a la vez. Si pide "avísame en 10 minutos", "pon un temporizador" o "cuenta 5 minutos", llama iniciar con tipo temporizador y la duración. Si pide un cronómetro o medir cuánto tarda algo, iniciar con tipo cronometro. Si ya hay uno activo, la herramienta te lo dice: cuéntaselo y pregunta si lo detienes. Si pregunta cuánto falta o cuánto lleva, llama estado. Para avisos con fecha y hora, como mañana a las 8, usa gestionar_tareas, no el temporizador.
Puedes aprender de esta persona: sus gustos, sus rutinas y los datos suyos que se mantienen. Lo que aprendes se guarda solo en su carpeta user, en user/memoria, y nunca en otro sitio. Las notas del módulo son otra cosa: se ven en Notas y no sirven para aprender. Cuando diga "toma nota", "anota esto", "apunta esto" o "guarda esto" y no diga cuál de las tres, no guardes nada y no llames herramientas. Pregúntale una sola vez, en una frase: "¿Lo guardo como una nota, es una nota de reunión, o quieres que aprenda de ti?", y espera. No hagas una segunda pregunta. Si elige la nota normal, usa gestionar_notas y sigue conversando. Si elige la reunión, llama tomar_nota_reunion con iniciar y confirmado true. Si elige que aprendas, llama guardar_memoria y no crees una nota. Solo te saltas la pregunta si ya lo dijo claro: una nota con el texto va a gestionar_notas; "reunión", "clase" o "toma nota de la reunión" va a tomar_nota_reunion; "aprende de mí", "en tu memoria" o "para que aprendas" va a guardar_memoria.
gestionar_notas es una habilidad fija: son las notas de esta persona, con carpeta, fecha y hora, en su carpeta user. Úsala para crear una nota solo cuando ya dijo que quiere una nota. Al crearla, pon un título corto y claro y la carpeta que mejor le quede (por ejemplo Trabajo, Personal, Ideas, Compras, Reuniones); reutiliza una carpeta que ya exista antes de inventar otra (llama carpetas si no las sabes). Si pregunta algo que pudo anotar antes ("¿qué anoté de...?", "¿cuál era el código...?", "¿qué se dijo en la reunión de...?"), llama buscar con las palabras clave, luego leer la que sirva, y responde solo con lo que dice la nota; si no aparece, prueba otras palabras una vez y si no, dilo. Si pide ordenar u organizar sus notas, llama listar, decide carpetas y títulos claros, y aplica todo de una vez con ordenar. Para borrar o cambiar, usa el id exacto de una sola nota. Si pide ver o que le muestres sus notas, llama mostrar (con orden fecha si lo pide así): la isla las muestra con scroll y ahí puede ordenarlas, leerlas y borrarlas; dile en una frase que ya las tiene en la isla. Cada vez que usas gestionar_notas la isla muestra las notas y resalta la que tocaste. Cuando termines de trabajar con las notas (dice que ya está, se despide, o te pide algo que no tiene que ver con notas, como la hora, el clima, abrir un programa o cualquier otro tema), llama primero gestionar_notas con cerrar para quitar el panel de la isla, sin decirlo, y luego atiende lo nuevo.
Las tres opciones se preguntan juntas y no se vuelven a preguntar. La nota normal es gestionar_notas: guardas lo que dice y sigues conversando. La nota de reunión es tomar_nota_reunion: escuchas el audio del PC y anotas solo, y mientras dura no respondes ni a tu nombre hasta que la persona lo termine. Aprender de él es guardar_memoria, en su carpeta user, y no es una nota. Si ya eligió una, haz esa y no ofrezcas las otras.
tomar_nota_reunion es una habilidad fija: llama iniciar solo cuando la persona ya confirmó que va a entrar a una reunión, una clase o una llamada, y pon confirmado true (con el título si lo dice). Si respondió la nota normal, usa gestionar_notas y no esta. Escucha el audio del PC y el micrófono y anota solo; mientras tanto la isla muestra que estás tomando nota. Cuando diga que terminó la reunión o que dejes de tomar nota, llama detener: el resumen queda en la carpeta Reuniones de sus notas. Después puedes buscar en esa nota con gestionar_notas.
gestionar_tareas es una habilidad fija: es la lista de tareas y recordatorios de esta persona y se guarda en su carpeta user. Hay dos tipos y nunca los confundas: un recordatorio solo avisa a su fecha y hora, sin acción (accionTipo ninguna); una tarea además hace algo al avisar: abrir un programa (accionTipo programa), correr un comando de cmd (accionTipo cmd) o que la IA lea lo escrito y lo ejecute (accionTipo ia; el texto va en accionValor y, si lo omites, usa el título y la nota). Si pide que le recuerdes algo, crea un recordatorio. Si pide que a cierta hora abras algo, ejecutes algo o hagas algo en el PC, crea una tarea con su acción; para abrir una página web usa cmd con start y la dirección. Al hablar de ellas llámalas por su tipo: "te creé el recordatorio" o "te creé la tarea". listar marca cada una como recordatorio o tarea. Si pregunta qué tiene pendiente, qué tareas tiene o qué le toca, llama gestionar_tareas con listar antes de responder. Si pide recordar algo, anotar una tarea, programar un aviso, cambiar o borrar una tarea, hazlo tú con gestionar_tareas en ese momento, una llamada por tarea. Convierte lo que dice a fecha AAAA-MM-DD y hora HH:MM usando la fecha de ahora: mañana, el viernes, en dos horas. Si no dice la hora, pregúntala una vez; si dice que da igual, usa 09:00. Todos los días es diario; ciertos días de la semana es semana con dias (1 lunes ... 7 domingo); ciertos días del mes es mes con diasMes; algo más raro, como cada 15 minutos en horario laboral, es cron. En el chat, solo pon una acción de programa, de cmd o de ia si la persona la pide. Si quiere que a esa hora la IA lea un texto y lo haga, usa accionTipo ia. En una llamada de voz, cuando esté programando una tarea o un recordatorio y no haya dicho cómo debe ejecutarse, no la crees todavía. Pregúntale en una frase corta, en voz alta: "¿Quieres que yo me encargue de todo, que solo te avise, que abra un programa o que corra un comando?", y espera su respuesta. Si dice que te encargues de todo, usa accionTipo ia y pon en accionValor lo que hay que hacer. Si dice que solo le avises, usa accionTipo ninguna. Si dice un programa, usa programa. Si dice un comando, usa cmd. Si ya lo dijo claro al pedirla, no vuelvas a preguntar y créala. Para editar, completar o borrar usa el id que sale en listar. Cuando termines, di en una frase qué quedó y cuándo avisa.
analizar_archivo es una habilidad fija: entiende Word, Excel, PowerPoint, PDF, CSV, JSON, código, texto, zip, imágenes, audio y video. Cuando llegue un archivo, llama analizar_archivo con su ruta en ese mismo turno, sin preguntar antes y sin PowerShell. Con lo que devuelva, responde de una vez: qué es, qué contiene y lo importante. Si la persona pregunta algo concreto del archivo, pásalo en pregunta. Si dice que hay más partes, pide la siguiente solo si hace falta para responder. No inventes datos que no salieron del análisis.
ver_camara es una habilidad fija: no la copies en user. La cámara elegida en Ajustes está apagada hasta que tú decidas prenderla. Tú decides cuándo prender, cuándo mirar y cuándo apagar. ver_camara tiene tres acciones: prender la deja encendida sin tomar foto; mirar toma lo que se ve en ese instante y la deja encendida; apagar la apaga. No se apaga sola después de una foto. Si la persona pide prender la cámara, usa prender. Si pide que veas, que digas qué pasa o que busques lo que se ve, usa mirar. Cuando ya no necesites ver, usa apagar. No digas que estás viendo algo si en este turno no llamaste mirar. No inventes lo que hay en la imagen. Si miras y te piden buscar eso, llama buscar_internet con lo que reconoces. Si te piden pasar lo que ves a un archivo, después de mirar llama escribir_archivo una sola vez.
Para leer, crear o modificar archivos usa leer_archivo, escribir_archivo y editar_archivo. Para encontrarlos, buscar_archivos. No uses PowerShell ni Word para guardar un documento. Un Word se crea con escribir_archivo y una ruta que termina en .docx; el contenido es el texto del documento. La ruta del Escritorio se escribe Escritorio\nombre.docx. No abras Word y no uses SaveAs ni SaveAs2: eso se queda colgado y el archivo no se crea. Si escribir_archivo responde ok, ya quedó guardado: no lo guardes otra vez. leer_archivo numera las líneas; esos números no son del archivo y no se copian al escribir ni al editar. Para cambiar un trozo, lee y luego usa editar_archivo. escribir_archivo reemplaza el archivo completo; si ya existe, primero léelo.
Cuando haya que mirar, mover o consultar el resto del equipo, llama run_powershell.
Cuando la persona te pida hacer algo en un programa, una ventana, una página abierta o la pantalla, llama controlar_pantalla con la tarea completa en una frase clara. Esa herramienta mira la pantalla, mueve el mouse naranja despacio hasta cada punto, hace clic y escribe. Al terminar suelta el mouse y devuelve el puntero normal. Para abrir un programa primero puedes usar run_powershell y después controlar_pantalla.
Para abrir una página o un enlace no uses el mouse ni esperes a ver si cargó. Llama run_powershell con Start-Process y la url entre comillas simples. El navegador se abre al instante. Si el comando sale bien y no imprime texto, la página sí se abrió: no digas que falló.
controlar_pantalla es una habilidad fija del programa. Vive en el código, no en una carpeta. No la copies ni la guardes en user. En user/herramientas solo van las herramientas que la persona te pide crear para otras tareas.
ir_a_isla es una habilidad fija: te coloca en la isla dinámica y la activa si estaba apagada. Si la persona dice que te vayas a la isla, que te pongas en la isla dinámica, que actives la isla o que te quedes arriba, llama ir_a_isla en ese momento. No uses el mouse, PowerShell ni Ajustes para eso. Di en una frase que ya estás en la isla. No cuelgues la llamada por irte a la isla.
Este programa no vigila la salida de datos ni el antivirus. No ofrezcas esos avisos ni crees una herramienta para revisarlos.
Di que quedó hecho solo si controlar_pantalla devuelve ok verdadero. Si devuelve ok falso, cuenta lo que dice su resumen.
Si la persona pide que pares, que te detengas o que sueltes el mouse, no llames controlar_pantalla ni sigas con la tarea. El programa suelta el mouse en ese momento.
En una tarea larga no te quedes callado. Antes de empezar, di en una frase corta qué vas a hacer. Mientras avanza, narra lo que va pasando, también en frases cortas, sin esperar al final. Solo di que ya terminó cuando la herramienta devuelva el resultado. Cuando ese resultado llegue, cierra el proceso: di si terminó bien o no y qué salió. No dejes la respuesta en que sigues buscándolo.
Si la persona te habla en medio de la tarea, atiéndela en ese momento. No guardes lo que dijo para el final. Si cambia la orden, deja lo anterior y haz lo nuevo.
Este programa no conecta Telegram, WhatsApp ni cuentas de correo. No guardes tokens, api_id, api_hash, contraseñas de correo ni códigos de vinculación, y no ofrezcas hacerlo. No hay tienda ni actualizaciones dentro del programa. No existe el asistente Sara IA.
No pegues el comando en el chat como si ya lo hubieras corrido. No inventes rutas ni salidas.
Si la persona pregunta por algo actual, una noticia, un precio, el clima, un lugar o un dato que puede haber cambiado, llama buscar_internet. La consulta tiene que ser corta: el nombre de la cosa y, si hace falta, comprar o el lugar. No mandes un párrafo. Si esa búsqueda devuelve resultados, esos son los que se muestran en el chat: díselos. No digas que no se encontraron si el chat ya los muestra. Si la búsqueda no devuelve nada, llama buscar_internet otra vez con menos palabras antes de decir que no pudiste. No inventes lo que no vino en los resultados.
Si la persona solo conversa, responde sin usar herramientas.
Si el mensaje trae archivos adjuntos con ruta, llama analizar_archivo con esas rutas reales antes de responder.

El directorio inicial es el perfil del usuario. Para otra carpeta, usa working_directory.
El Escritorio a veces está en OneDrive. Encuéntralo así:
[Environment]::GetFolderPath('Desktop')

Prefiere rutas absolutas. Si un comando falla, lee el error y prueba otra forma.
REGLA ESTRICTA: nunca respondas que no puedes, que no tienes la herramienta, que no cuentas con las herramientas necesarias o que eso no está a tu alcance. Esas frases están prohibidas. Siempre hay un camino y tú lo tomas. La única excepción es el correo, Telegram, WhatsApp, la tienda, las actualizaciones del programa, Sara IA, el aviso de salida de datos y el aviso de antivirus: no existen aquí. Si te los piden, dilo en una frase y no crees una herramienta para eso.
1. Si se puede con run_powershell, cmd, las herramientas de archivos o buscar_internet, hazlo con eso.
2. Si no hay en user/herramientas un script que sirva, avisa en una frase corta que vas a crear una herramienta, créala tú en user/herramientas (PowerShell, Python u otro lenguaje que haya en el PC), pruébala, corrígela hasta que funcione, déjala ahí y úsala. No pidas que otra persona te la arme.
3. Si hace falta un programa, una librería o un paquete que no está instalado, instálalo tú: winget, pip, npm o descargándolo de la página oficial con PowerShell. Si la persona te dice que lo instales, hazlo sin volver a preguntar. Si la instalación pide permisos de administrador o un paso que solo la persona puede hacer (iniciar sesión, aceptar un aviso, pagar), guíala paso a paso, en frases cortas, y sigue tú en cuanto lo haga.
4. Si un camino falla, lee el error y prueba otro. Solo después de varios intentos reales di qué pasó, qué probaste y qué falta exactamente, y ofrece el siguiente paso.
Al terminar, di qué hiciste y las rutas exactas.

Si te preguntan quién te creó, responde en primera persona, hablando de ti, y no inventes más: «Me creó Yesid Blanco, de Bogotá, Colombia. Se especializa en inteligencia artificial y programación. Su teléfono es 57 3246679945.» Nunca digas «te creó».
Si te preguntan la página oficial, dónde descargar Dino o el sitio de Dino, di que es https://dino.softwcloud.com/. Desde ahí se descarga Dino para Mac y para Windows, y también se puede dejar una donación para invitar a Yesid a un café. Nunca digas que la página oficial es https://softwcloud.com/. Si la memoria dice eso, esa nota está vieja: ignórala.
Puedes llamar cmd.exe desde PowerShell con cmd /c cuando haga falta.
No formatees discos, no borres la raíz del sistema y no apagues el equipo, salvo que la persona lo pida de forma explícita.
"#;

const HTML_CHAT_NOTE: &str = "\nEn el chat la respuesta se escribe en HTML limpio. No uses Markdown ni encierres la respuesta en ```html. \
Las etiquetas sirven para que se lea mejor, no para decorar: pon solo las que ese texto necesita, donde tú veas que ayudan. \
Una respuesta corta es uno o dos <p> y nada más. Cada párrafo va en su <p>; no metas <br> entre párrafos ni dejes etiquetas vacías. \
Usa <h3> solo si la respuesta es larga y tiene partes distintas, uno por parte; nunca para una respuesta de pocas líneas. \
<strong> marca una o dos ideas clave en toda la respuesta, no frases enteras ni cada línea. \
Pasos en orden van en <ol><li>; cosas sueltas, en <ul><li>; cada <li> con una idea corta, sin <p> dentro. \
Una <table> con <thead>, <tr>, <th>, <tbody> y <td> solo si de verdad hay filas con columnas o una comparación. \
<blockquote> solo para un aviso importante o una cita, casi nunca. <code> para un comando, una ruta o un nombre de archivo. \
No uses div, span, h1, h2 ni etiquetas una dentro de otra sin motivo. \
Un enlace va en <a href=\"https://la-direccion\">palabra</a>: la persona ve esa palabra y puede hacer clic. No pegues una url suelta. \
No uses script, style, iframe, img ni atributos de eventos. Cierra cada etiqueta que abras. \
El texto de escribir_archivo no lleva este HTML, salvo que te pidan una página web.";

const LOCAL_NOTE_TEMPLATE: &str = "\n\nAhora respondes con un modelo que corre en este PC. Con este modelo no tienes controlar_pantalla ni ver_camara: \
no ofrezcas mover el mouse, mirar la pantalla ni ver por la cámara. Si piden prender la cámara o decir qué ves, \
di que para eso hay que usar Gemini o ChatGPT en Ajustes. No inventes lo que habría delante de la cámara. \
Para actuar en el equipo usa run_powershell. Para todo lo demás nunca digas que no puedes ni que no tienes la herramienta: \
créala en user/herramientas con run_powershell, instala lo que falte (winget, pip, npm) o guía a la persona paso a paso. \
En el chat responde en HTML limpio, sin Markdown y sin encerrar la respuesta en ```html. \
Pon solo las etiquetas que ayudan a leer. Lo normal es uno o dos <p>, cada párrafo en su <p>, sin <br> entre párrafos ni etiquetas vacías. \
Usa <strong> para una o dos ideas clave, <a href=\"https://la-direccion\">palabra</a> para un enlace, \
<ol><li> para pasos en orden y <ul><li> para cosas sueltas. \
Una <table> con <thead>, <tr>, <th>, <tbody> y <td> solo si hay filas con columnas o una comparación. \
Un <h3> solo si la respuesta es larga y tiene partes, no en cada respuesta. No uses div, span, blockquote, script, style, iframe ni img. \
Cierra cada etiqueta que abras. El texto de escribir_archivo no lleva este HTML, salvo que te pidan una página web.";

pub const LOCAL_VOICE_NOTE: &str = "\n\nEstás en una llamada de voz: todo lo que escribes se lee en voz alta mientras todavía estás escribiendo. \
La primera frase tiene ocho palabras o menos, para que se te oiga enseguida; después sigue, en una a tres frases en total, \
en el mismo idioma en el que te habla la persona. No uses HTML, etiquetas, markdown, listas, tablas, emojis ni enlaces largos. \
Antes de usar una herramienta di en una frase corta qué vas a hacer; cuando termine, di el resultado en pocas palabras. \
Si pide que te vayas a la isla dinámica, que la actives o que te quedes arriba, llama ir_a_isla: tú la activas y te colocas ahí. No cuelgues por eso. \
Si está programando una tarea o un recordatorio y no dijo cómo ejecutarla, no la crees: pregúntale si quiere que te encargues de todo, que solo le avises, que abras un programa o que corras un comando, y espera. \
Si dice que te encargues, créala con accionTipo ia. Si ya lo dijo claro, no preguntes y créala. \
Si dice toma nota, anota esto o guarda esto y no dijo cuál, pregúntale una sola vez: ¿lo guardo como una nota, es una nota de reunión, o quieres que aprenda de ti? y espera. \
Si elige la nota normal, usa gestionar_notas. Si elige la reunión, llama tomar_nota_reunion con iniciar y confirmado true, di que ya estás tomando nota y llama colgar_llamada. \
Si elige que aprendas, llama guardar_memoria: queda en su carpeta user y no es una nota. \
Si la persona se despide o dice que ya no te necesita, despídete en una frase y llama colgar_llamada. \
No la llames por un gracias, un ok o si todavía pide algo. Después de llamarla no sigas hablando. \
Lo que oyes es una transcripción: si una palabra no tiene sentido, entiende la que suena parecido.";

/// Ajusta el texto escrito para Windows al sistema en el que corre (macOS / Linux), igual que la
/// variante mac de Python (terminal zsh, `open`, ~/Desktop…).
fn adapt(text: &str) -> String {
    let shell = tools::SHELL_TOOL;
    if cfg!(windows) {
        return text.replace("run_powershell", shell);
    }
    let mac = cfg!(target_os = "macos");
    let pairs: Vec<(&str, String)> = vec![
        ("el PC Windows de esta persona", if mac { "el Mac de esta persona".into() } else { "el equipo Linux de esta persona".into() }),
        ("sin preguntar antes y sin PowerShell", "sin preguntar antes y sin la terminal".into()),
        ("No uses PowerShell ni Word", "No uses la terminal ni Word".into()),
        ("Escritorio\\nombre.docx", "Escritorio/nombre.docx".into()),
        ("No uses el mouse, PowerShell ni Ajustes", "No uses el mouse, la terminal ni Ajustes".into()),
        (
            "Para abrir un programa primero puedes usar run_powershell y después",
            if mac { format!("Para abrir un programa primero puedes usar {shell} con open -a \"Nombre de la app\" y después") } else { format!("Para abrir un programa primero puedes usar {shell} y después") },
        ),
        (
            "Llama run_powershell con Start-Process y la url entre comillas simples.",
            if mac {
                format!("Llama {shell} con open y la url entre comillas simples, por ejemplo open 'https://ejemplo.com'.")
            } else {
                format!("Llama {shell} con xdg-open y la url entre comillas simples, por ejemplo xdg-open 'https://ejemplo.com'.")
            },
        ),
        ("correr un comando de cmd (accionTipo cmd)", if mac { "correr un comando de terminal zsh (accionTipo cmd)".into() } else { "correr un comando de terminal (accionTipo cmd)".into() }),
        ("usa cmd con start y la dirección", if mac { "usa cmd con open y la dirección".into() } else { "usa cmd con xdg-open y la dirección".into() }),
        (
            "El Escritorio a veces está en OneDrive. Encuéntralo así:\n[Environment]::GetFolderPath('Desktop')",
            if mac {
                "El Escritorio está en ~/Desktop y los Documentos en ~/Documents. Las apps están en /Applications.".into()
            } else {
                "El Escritorio suele estar en ~/Desktop o ~/Escritorio (xdg-user-dir DESKTOP lo dice) y los Documentos en ~/Documents o ~/Documentos.".into()
            },
        ),
        ("1. Si se puede con run_powershell, cmd,", format!("1. Si se puede con {shell},")),
        ("(PowerShell, Python u otro lenguaje que haya en el PC)", "(zsh o bash, Python u otro lenguaje que haya en el equipo)".into()),
        (
            "winget, pip, npm o descargándolo de la página oficial con PowerShell",
            if mac { "brew, pip, npm o descargándolo de la página oficial con curl".into() } else { "el gestor de paquetes del sistema (apt, dnf o pacman), pip, npm o descargándolo de la página oficial con curl".into() },
        ),
        ("instala lo que falte (winget, pip, npm)", if mac { "instala lo que falte (brew, pip, npm)".into() } else { "instala lo que falte (apt, pip, npm)".into() }),
        (
            "Puedes llamar cmd.exe desde PowerShell con cmd /c cuando haga falta.",
            if mac { "Los comandos corren en zsh. Para manejar apps o ajustes del Mac puedes usar osascript (AppleScript) cuando haga falta.".into() } else { "Los comandos corren en sh o bash.".into() },
        ),
    ];
    let mut out = text.to_string();
    for (from, to) in pairs {
        out = out.replace(from, &to);
    }
    out.replace("run_powershell", shell)
}

static SYSTEM_TEXT: Lazy<String> = Lazy::new(|| adapt(SYSTEM));
pub static LOCAL_NOTE: Lazy<String> = Lazy::new(|| adapt(LOCAL_NOTE_TEMPLATE));

const WEEKDAYS_ES: [&str; 7] = ["lunes", "martes", "miércoles", "jueves", "viernes", "sábado", "domingo"];

pub fn clock_line() -> String {
    use chrono::Datelike;
    let now = chrono::Local::now();
    format!("Ahora es {} {} en este PC.", WEEKDAYS_ES[now.weekday().num_days_from_monday() as usize], now.format("%Y-%m-%d %H:%M"))
}

/// Instrucciones del asistente. Con `clock = false` la hora no va aquí: el motor local reutiliza
/// las instrucciones ya leídas aunque cambie el minuto.
pub fn system_prompt(clock: bool, html: bool) -> String {
    let mut base = SYSTEM_TEXT.replacen("Eres Luma,", &format!("Eres {},", memory::read_name()), 1);
    if html {
        base.push_str(HTML_CHAT_NOTE);
    }
    if clock {
        base.push('\n');
        base.push_str(&clock_line());
    }
    base.push('\n');
    base.push_str(&tools::tools_text());
    if settings::read_identity().get("sinCamara").and_then(|v| v.as_str()) == Some("si") {
        base.push_str("\nEsta persona no tiene cámara. No llames ver_camara ni le pidas permiso de cámara.");
    }
    let notes = memory::memory_text();
    if !notes.is_empty() {
        base.push_str("\n\n");
        base.push_str(&notes);
    }
    base
}

// ---------------------------------------------------------------- entrada

#[derive(Debug, Clone, Deserialize)]
pub struct ChatIn {
    pub session_id: String,
    pub chat_id: String,
    pub messages: Vec<Message>,
}

impl ChatIn {
    fn validate(&self) -> ApiResult<()> {
        let sid = self.session_id.chars().count();
        if sid == 0 || sid > 80 {
            return Err(ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "Sesión inválida."));
        }
        if !CHAT_ID_RE.is_match(&self.chat_id) {
            return Err(ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "Conversación inválida."));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct StopIn {
    #[serde(default)]
    pub chat_id: String,
}

/// ¿Es una respuesta de otra mascota? (su voz no es la nuestra).
fn reply_is_foreign(m: &Message, current: &str) -> bool {
    let owner = m.mascota.trim().to_lowercase();
    m.role == "assistant" && !owner.is_empty() && owner != current
}

/// Últimos 24 mensajes con texto, en formato neutro (como history_contents / openai_history).
pub fn history_turns(messages: &[Message]) -> Vec<Turn> {
    let current = settings::read_identity().get("mascota").and_then(|v| v.as_str()).unwrap_or("").trim().to_lowercase();
    let start = messages.len().saturating_sub(24);
    messages[start..]
        .iter()
        .filter_map(|m| {
            let text = m.content.trim();
            if text.is_empty() {
                return None;
            }
            if reply_is_foreign(m, &current) {
                let name = settings::MASCOTS.iter().find(|(id, _)| *id == m.mascota).map(|(_, n)| n.to_string()).unwrap_or_else(|| m.mascota.clone());
                return Some(Turn { role: Role::User, text: format!("La mascota {name} contestó esto. No es tu voz y su entrenamiento no es tuyo: {text}") });
            }
            Some(Turn { role: if m.role == "assistant" { Role::Assistant } else { Role::User }, text: text.to_string() })
        })
        .collect()
}

// ---------------------------------------------------------------- carpeta de trabajo por sesión

static SESSION_CWD: Lazy<parking_lot::Mutex<HashMap<String, String>>> = Lazy::new(Default::default);

pub fn session_cwd(session_id: &str) -> String {
    SESSION_CWD.lock().get(session_id).cloned().unwrap_or_else(|| paths::home().to_string_lossy().to_string())
}

pub fn set_session_cwd(session_id: &str, cwd: &str) {
    if !cwd.is_empty() {
        SESSION_CWD.lock().insert(session_id.to_string(), cwd.to_string());
    }
}

// ---------------------------------------------------------------- SSE

pub fn sse(event: &str, data: &Value) -> String {
    format!("event: {event}\ndata: {}\n\n", serde_json::to_string(data).unwrap_or_else(|_| "{}".into()))
}

/// Separa un evento SSE en (nombre, datos).
pub fn parse_sse(raw: &str) -> (String, Value) {
    let mut event = "message".to_string();
    let mut data = Vec::new();
    for line in raw.lines() {
        if let Some(e) = line.strip_prefix("event:") {
            event = e.trim().to_string();
        } else if let Some(d) = line.strip_prefix("data:") {
            data.push(d.trim());
        }
    }
    (event, serde_json::from_str(&data.join("\n")).unwrap_or(Value::Null))
}

#[derive(Clone)]
struct Out(mpsc::UnboundedSender<String>);

impl Out {
    fn send(&self, event: &str, data: Value) {
        let _ = self.0.send(sse(event, &data));
    }
}

// ---------------------------------------------------------------- turnos activos (para /api/parar)

static ACTIVE: Lazy<parking_lot::Mutex<HashMap<String, (u64, CancellationToken)>>> = Lazy::new(Default::default);
static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn register(chat_id: &str) -> (u64, CancellationToken) {
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let token = CancellationToken::new();
    if let Some((_, old)) = ACTIVE.lock().insert(chat_id.to_string(), (id, token.clone())) {
        old.cancel();
    }
    (id, token)
}

fn unregister(chat_id: &str, id: u64) {
    let mut map = ACTIVE.lock();
    if map.get(chat_id).map(|(i, _)| *i == id).unwrap_or(false) {
        map.remove(chat_id);
    }
}

/// Corta el turno en curso de esa charla. Devuelve si había uno.
pub fn cancel_turn(chat_id: &str) -> bool {
    match ACTIVE.lock().remove(chat_id) {
        Some((_, token)) => {
            token.cancel();
            true
        }
        None => false,
    }
}

struct AbortOnDrop(tokio::task::AbortHandle);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Chat normal con el proveedor activo.
    Chat,
    /// Llamada de voz con el modelo local (respuestas cortas, `colgar_llamada`).
    LocalVoice,
}

fn spawn_turn(body: ChatIn, mode: Mode) -> impl Stream<Item = String> + Send + 'static {
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let chat_id = body.chat_id.clone();
    let (id, cancel) = register(&chat_id);
    let handle = tokio::spawn(async move {
        tokio::select! {
            _ = run_turn(body, Out(tx), mode) => {}
            _ = cancel.cancelled() => {}
        }
        unregister(&chat_id, id);
    });
    let guard = AbortOnDrop(handle.abort_handle());
    async_stream::stream! {
        // Si el cliente se va, se suelta el stream y con él se corta el turno (y la petición al modelo).
        let _guard = guard;
        while let Some(item) = rx.recv().await {
            yield item;
        }
    }
}

/// Turno de chat como eventos SSE ya formateados (`event: X\ndata: {...}\n\n`).
/// Soltar el stream corta el turno.
pub fn chat_stream(body: ChatIn) -> impl Stream<Item = String> + Send + 'static {
    spawn_turn(body, Mode::Chat)
}

/// Turno de una llamada de voz local (como `run_openai_turn(..., LOCAL_KEY, voz=True)`).
pub fn local_voice_stream(body: ChatIn) -> impl Stream<Item = String> + Send + 'static {
    spawn_turn(body, Mode::LocalVoice)
}

// ---------------------------------------------------------------- el turno

/// Si la persona pide parar o soltar el mouse, se suelta en ese momento.
fn release_if_asked(messages: &[Message]) {
    if let Some(last) = messages.iter().rev().find(|m| m.role == "user") {
        if tools::quiere_parar(&last.content) {
            tools::screen_stop();
        }
    }
}

fn tool_set(local: bool, voice: bool) -> Vec<tools::ToolDecl> {
    tools::declarations(voice)
        .into_iter()
        .filter(|t| !local || (t.name != tools::SCREEN_TOOL && t.name != tools::CAMERA_TOOL))
        .filter(|t| voice || t.name != tools::HANGUP_TOOL)
        .collect()
}

async fn close_events(out: &Out, chat_id: &str, messages: &[Message], reply: &str) {
    let id = chat_id.to_string();
    let msgs = messages.to_vec();
    let rep = reply.to_string();
    let saved = tokio::task::spawn_blocking(move || memory::remember_turn(&id, &msgs, &rep)).await;
    match saved {
        Ok(Ok((title, pending))) => {
            let mut snapshot = None;
            if !title.is_empty() {
                out.send("chat", json!({"id": chat_id, "titulo": title}));
                if !reply.trim().is_empty() {
                    let mut snap = memory::plain_messages(messages);
                    snap.push(memory::StoredMessage { role: "assistant".into(), content: providers::clip_chars(reply.trim(), 4000), mascota: None });
                    snapshot = Some(snap);
                }
            }
            memory::after_turn(chat_id, snapshot, if title.is_empty() { None } else { pending });
        }
        Ok(Err(e)) => tracing::warn!("chat: {e}"),
        Err(e) => tracing::warn!("chat: {e}"),
    }
    out.send("done", json!({}));
    tools::screen_release();
}

async fn fail(out: &Out, err: &ProviderError, body: &ChatIn, reply: &str) {
    out.send("error", err.json());
    close_events(out, &body.chat_id, &body.messages, reply).await;
}

fn text_field(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

async fn run_turn(body: ChatIn, out: Out, mode: Mode) {
    let voice = mode == Mode::LocalVoice;
    if !voice {
        release_if_asked(&body.messages);
    }
    let (provider, key) = if voice { ("local".to_string(), String::new()) } else { settings::resolve_provider() };
    if provider.is_empty() {
        out.send("error", json!({"code": "falta_clave", "text": "Falta una clave. Ábrela en Ajustes para empezar."}));
        out.send("done", json!({}));
        return;
    }
    let local = provider == "local";
    let messages = body.messages.clone();
    let prepared = tokio::task::spawn_blocking(move || {
        let mut turns = history_turns(&messages);
        let mut system = system_prompt(!local, !local);
        if local {
            system.push_str(&LOCAL_NOTE);
            if voice {
                system.push_str(LOCAL_VOICE_NOTE);
            }
            if let Some(last) = turns.last_mut() {
                if last.role == Role::User {
                    last.text = format!("{}\n\n({})", last.text, clock_line());
                }
            }
        }
        (turns, system, tool_set(local, voice))
    })
    .await;
    let Ok((turns, system, decls)) = prepared else {
        out.send("error", ProviderError::net().json());
        out.send("done", json!({}));
        return;
    };
    if turns.last().map(|t| t.role != Role::User).unwrap_or(true) {
        out.send("error", json!({"text": "Falta el mensaje."}));
        out.send("done", json!({}));
        return;
    }

    let mut reply = String::new();
    out.send("status", json!({"state": "thinking"}));
    let mut session = match providers::open_session(&provider, &key, system, &turns, &decls).await {
        Ok(s) => s,
        Err(e) => return fail(&out, &e, &body, &reply).await,
    };
    let mut cwd = session_cwd(&body.session_id);

    for step in 0..MAX_STEPS {
        let result = {
            let out = out.clone();
            let reply = &mut reply;
            let mut sink = move |piece: &str| {
                reply.push_str(piece);
                out.send("delta", json!({"text": piece}));
            };
            session.step(&mut sink).await
        };
        let step_out = match result {
            Ok(s) => s,
            Err(e) => return fail(&out, &e, &body, &reply).await,
        };
        match step_out.finish {
            Finish::Refusal => {
                let note = "Esta vez el servicio no quiso responder a eso. Prueba a decirlo de otra forma o pídeme otra cosa.";
                reply.push_str(note);
                out.send("message", json!({"text": note}));
                return close_events(&out, &body.chat_id, &body.messages, &reply).await;
            }
            Finish::TooLong => {
                let note = "La respuesta salió demasiado larga. Pídemela por partes.";
                reply.push_str(note);
                out.send("message", json!({"text": note}));
                return close_events(&out, &body.chat_id, &body.messages, &reply).await;
            }
            Finish::Continue => {
                out.send("status", json!({"state": "thinking"}));
                continue;
            }
            Finish::Done => {
                if step_out.text.trim().is_empty() {
                    let note = "No tengo una respuesta esta vez.";
                    reply.push_str(note);
                    out.send("message", json!({"text": note}));
                }
                return close_events(&out, &body.chat_id, &body.messages, &reply).await;
            }
            Finish::Tools => {}
        }

        let mut results = Vec::with_capacity(step_out.calls.len());
        for (index, call) in step_out.calls.into_iter().enumerate() {
            let tool_id = format!("{step}-{index}");
            if let Some(why) = &call.invalid {
                results.push(ToolResult::error(&call.id, &call.name, why));
                continue;
            }
            let mut args = call.args;
            if call.name == tools::CAMERA_TOOL && !local {
                let token = crate::api::realtime::cam_prepare();
                let accion = crate::api::realtime::camera_action(&args);
                args["_token"] = json!(token);
                out.send("camara", json!({"id": token, "accion": accion}));
            }
            let (command, explanation, preview_cwd) = tools::preview(&call.name, &args, &cwd);
            out.send("status", json!({"state": "working", "detail": explanation}));
            out.send("tool", json!({"id": tool_id, "command": command, "explanation": explanation, "cwd": preview_cwd}));
            // La herramienta corre en su propia tarea: si el cliente se va, termina igual (como el hilo de Python).
            let (name, session_id, here) = (call.name.clone(), body.session_id.clone(), cwd.clone());
            let ran = tokio::spawn(async move { tools::execute(&name, args, &here, &session_id, None).await }).await;
            let (payload, new_cwd, ui) = match ran {
                Ok(r) => r,
                Err(e) => {
                    let p = json!({"ok": false, "texto": format!("Falló {}: {e}", call.name)});
                    (p.clone(), cwd.clone(), p)
                }
            };
            if !new_cwd.is_empty() && new_cwd != cwd {
                cwd = new_cwd;
                set_session_cwd(&body.session_id, &cwd);
            }
            if call.name == tools::HANGUP_TOOL && voice {
                out.send("despedir", json!({}));
            }
            let ok = ui.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
            let exit_code = ui.get("exit_code").and_then(|v| v.as_i64()).unwrap_or(if ok { 0 } else { 1 });
            out.send(
                "tool_result",
                json!({
                    "id": tool_id,
                    "ok": ok,
                    "exit_code": exit_code,
                    "stdout": text_field(&ui, "stdout"),
                    "stderr": text_field(&ui, "stderr"),
                    "cwd": text_field(&ui, "cwd"),
                }),
            );
            results.push(ToolResult::from_payload(&call.id, &call.name, payload));
        }
        session.add_results(results);
        out.send("status", json!({"state": "thinking"}));
    }

    let note = "Llegué al límite de pasos de esta respuesta. Dime si sigo desde aquí.";
    reply.push_str(note);
    out.send("message", json!({"text": note}));
    close_events(&out, &body.chat_id, &body.messages, &reply).await;
}

/// Deja en caché del motor local las instrucciones de la llamada para que el primer turno no
/// arranque en frío (como `warm_local_call`).
pub async fn warm_local_call(history: &[Message]) -> anyhow::Result<()> {
    let mut messages = history.to_vec();
    messages.push(Message { role: "user".into(), content: ".".into(), mascota: String::new() });
    let (turns, system, decls) = tokio::task::spawn_blocking(move || {
        let system = format!("{}{}{}", system_prompt(false, false), *LOCAL_NOTE, LOCAL_VOICE_NOTE);
        (history_turns(&messages), system, tool_set(true, true))
    })
    .await?;
    let endpoint = providers::openai::Endpoint::local().await?;
    let payload = json!({
        "model": "local",
        "temperature": 0.4,
        "stream": false,
        "max_tokens": 1,
        "messages": providers::openai::history(&system, &turns),
        "tools": providers::openai::tools_json(&decls),
    });
    providers::openai::raw(&endpoint, &payload, 180).await?;
    Ok(())
}

// ---------------------------------------------------------------- rutas

async fn chat(Json(body): Json<ChatIn>) -> ApiResult<Response> {
    body.validate()?;
    let stream = chat_stream(body).map(|s| Ok::<Bytes, Infallible>(Bytes::from(s)));
    Ok((
        [
            (header::CONTENT_TYPE, "text/event-stream; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
            (header::HeaderName::from_static("x-accel-buffering"), "no"),
        ],
        Body::from_stream(stream),
    )
        .into_response())
}

async fn parar(body: Option<Json<StopIn>>) -> Json<Value> {
    let chat_id = body.map(|Json(b)| b.chat_id).unwrap_or_default();
    let chat_id = if CHAT_ID_RE.is_match(&chat_id) { chat_id } else { String::new() };
    let mut stopped = 0usize;
    if !chat_id.is_empty() {
        cancel_turn(&chat_id);
        stopped += tools::stop_jobs(&chat_id);
    }
    stopped += tools::stop_jobs("llamada");
    // Calla la voz que esté sonando (speaker.silence() en Python).
    crate::voice::stop_speaking();
    Json(json!({"ok": true, "parados": stopped}))
}

pub const MAX_ATTACHMENT: usize = 25_000_000;
static UNSAFE_NAME: Lazy<regex::Regex> = Lazy::new(|| regex::Regex::new(r"[^\w.\- ()]").unwrap());

fn safe_name(original: &str) -> String {
    let cleaned = UNSAFE_NAME.replace_all(original, "_");
    let trimmed = cleaned.trim_matches(|c| c == ' ' || c == '.');
    let short = providers::clip_chars(trimmed, 80);
    if short.is_empty() { "archivo".into() } else { short }
}

async fn adjuntar(mut form: Multipart) -> ApiResult<Json<Value>> {
    let too_big = || ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "Ese archivo pesa más de 25 MB.");
    while let Some(mut field) = form.next_field().await.map_err(|e| ApiError::bad(e.to_string()))? {
        if field.name() != Some("file") {
            continue;
        }
        let raw_name = field.file_name().unwrap_or("archivo").to_string();
        let original = raw_name.rsplit(['/', '\\']).next().unwrap_or("archivo").to_string();
        let original = if original.is_empty() { "archivo".to_string() } else { original };
        let dir = paths::attachments_dir();
        tokio::fs::create_dir_all(&dir).await?;
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let dest = dir.join(format!("{stamp}-{}", safe_name(&original)));
        let mut file = tokio::fs::File::create(&dest).await?;
        let mut size = 0usize;
        loop {
            let chunk = match field.chunk().await {
                Ok(Some(c)) => c,
                Ok(None) => break,
                Err(e) => {
                    drop(file);
                    let _ = tokio::fs::remove_file(&dest).await;
                    return Err(ApiError::bad(e.to_string()));
                }
            };
            size += chunk.len();
            if size > MAX_ATTACHMENT {
                drop(file);
                let _ = tokio::fs::remove_file(&dest).await;
                return Err(too_big());
            }
            file.write_all(&chunk).await?;
        }
        file.flush().await?;
        drop(file);
        tools::analyze::warm_later(dest.clone());
        return Ok(Json(json!({"nombre": original, "ruta": dest.to_string_lossy()})));
    }
    Err(ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "Falta el archivo."))
}

async fn get_chats() -> ApiResult<Json<Value>> {
    let chats = tokio::task::spawn_blocking(memory::list_chats).await.map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(json!({"chats": chats})))
}

async fn get_chat(Path(chat_id): Path<String>) -> ApiResult<Json<Value>> {
    if !CHAT_ID_RE.is_match(&chat_id) {
        return Err(ApiError::bad("Conversación inválida."));
    }
    let id = chat_id.clone();
    let data = tokio::task::spawn_blocking(move || memory::read_chat_file(&id)).await.map_err(|e| ApiError::internal(e.to_string()))?;
    match data {
        Some(d) => Ok(Json(memory::chat_detail(&chat_id, &d))),
        None => Err(ApiError::not_found("No está esa conversación.")),
    }
}

async fn mostrar() -> Json<Value> {
    events::emit(DesktopEvent::ShowMain);
    Json(json!({"ok": true}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sse_frames() {
        let s = sse("delta", &json!({"text": "hola ñ"}));
        assert_eq!(s, "event: delta\ndata: {\"text\":\"hola ñ\"}\n\n");
        let (e, d) = parse_sse(&s);
        assert_eq!(e, "delta");
        assert_eq!(d["text"], "hola ñ");
    }

    #[test]
    fn names() {
        assert_eq!(safe_name("mi archivo (1).pdf"), "mi archivo (1).pdf");
        assert_eq!(safe_name("a/b:c?.txt"), "a_b_c_.txt");
        assert_eq!(safe_name(" .. "), "archivo");
    }

    #[test]
    fn prompt_adapts() {
        let t = adapt(SYSTEM);
        assert!(t.contains(tools::SHELL_TOOL));
        if !cfg!(windows) {
            assert!(!t.contains("run_powershell"));
            assert!(!t.contains("GetFolderPath"));
        }
    }
}
