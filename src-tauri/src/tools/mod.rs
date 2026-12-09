//! Herramientas que el asistente puede usar (shell, archivos, búsqueda web, pantalla, cámara,
//! tareas, notas, temporizador, reunión, memoria, isla).
//!
//! CONTRATO con `providers`/`api::chat`:
//! - `declarations(call)` da los esquemas (JSON Schema estilo OpenAI) de cada herramienta.
//! - `preview(name, args, cwd)` -> (comando, explicación, carpeta) para mostrar el paso antes de ejecutarlo.
//! - `execute(...)` -> (payload para el modelo, nueva carpeta de trabajo, `ui` para el evento SSE).
//!   Si el payload trae una imagen (cámara / pantalla) va en `payload["_imagen"] = {"mime","base64"}`;
//!   el proveedor la quita del JSON y la manda como imagen.
//! - `on_step` (sólo `controlar_pantalla`) recibe `Value::String(frase)` con cada paso que da.

pub mod analyze;
pub mod files;
pub mod screen;
pub mod search;
pub mod shell;
pub mod vision;

use serde_json::{json, Value};
use std::sync::Arc;

pub use screen::{activo as screen_active, parar as screen_stop, promete_soltar, quiere_parar, soltar as screen_release};
pub use search::search_web;
pub use shell::run_shell;
pub use vision::vision_ask;

pub type StepFn = Arc<dyn Fn(Value) + Send + Sync>;

#[derive(Debug, Clone)]
pub struct ToolDecl {
    pub name: String,
    pub description: String,
    /// JSON Schema: {"type":"object","properties":{...},"required":[...]}
    pub parameters: Value,
}

/// Nombre de la herramienta de terminal en este sistema (igual que las versiones Python:
/// `run_powershell` en Windows, `run_terminal` en macOS; Linux usa `run_terminal`).
#[cfg(windows)]
pub const SHELL_TOOL: &str = "run_powershell";
#[cfg(not(windows))]
pub const SHELL_TOOL: &str = "run_terminal";

pub const CAMERA_TOOL: &str = "ver_camara";
pub const HANGUP_TOOL: &str = "colgar_llamada";
pub const SCREEN_TOOL: &str = "controlar_pantalla";
pub const SEARCH_TOOL: &str = "buscar_internet";
pub const TASKS_TOOL: &str = "gestionar_tareas";
pub const FILE_TOOLS: &[&str] = &["leer_archivo", "escribir_archivo", "editar_archivo", "buscar_archivos", "analizar_archivo"];
/// Habilidades fijas y su explicación por defecto.
pub const FIXED_TOOLS: &[(&str, &str)] = &[
    ("ir_a_isla", "Yendo a la isla"),
    (TASKS_TOOL, "Revisando tus tareas"),
    ("gestionar_temporizador", "Revisando el temporizador"),
    ("gestionar_notas", "Revisando tus notas"),
    ("guardar_memoria", "Guardando en mi memoria"),
    ("tomar_nota_reunion", "Tomando nota de la reunión"),
];

/// Explicación por defecto al correr la terminal.
#[cfg(windows)]
pub const SHELL_DEFAULT_EXPLANATION: &str = "Ejecutando en PowerShell";
#[cfg(not(windows))]
pub const SHELL_DEFAULT_EXPLANATION: &str = "Ejecutando en la terminal";

fn fixed_default(name: &str) -> Option<&'static str> {
    FIXED_TOOLS.iter().find(|(n, _)| *n == name).map(|(_, d)| *d)
}

pub fn is_file_tool(name: &str) -> bool {
    FILE_TOOLS.contains(&name)
}

pub fn is_fixed_tool(name: &str) -> bool {
    fixed_default(name).is_some()
}

/// ¿Es la herramienta de terminal? Acepta los nombres de todas las plataformas.
pub fn is_shell_tool(name: &str) -> bool {
    matches!(name, "run_powershell" | "run_terminal")
}

/// Texto de un argumento (como `str(args.get(k) or "")` en Python).
pub(crate) fn arg_str(args: &Value, key: &str) -> String {
    match args.get(key) {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(false)) => String::new(),
        Some(Value::Number(n)) if n.as_f64() == Some(0.0) => String::new(),
        Some(other) => other.to_string(),
    }
}

/// Entero de un argumento con valor por defecto si falta o es 0 (como `int(args.get(k) or d)`).
pub(crate) fn arg_int(args: &Value, key: &str, default: i64) -> i64 {
    let v = match args.get(key) {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f.trunc() as i64)),
        Some(Value::String(s)) => s.trim().parse::<f64>().ok().map(|f| f.trunc() as i64),
        Some(Value::Bool(b)) => Some(*b as i64),
        _ => None,
    };
    match v {
        Some(0) | None => default,
        Some(n) => n,
    }
}

fn first_non_empty(args: &Value, keys: &[&str]) -> String {
    keys.iter().map(|k| arg_str(args, k)).find(|s| !s.is_empty()).unwrap_or_default()
}

fn explanation_or(args: &Value, default: &str) -> String {
    let e = arg_str(args, "explanation").trim().to_string();
    if e.is_empty() { default.to_string() } else { e }
}

fn clip_chars(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

// ---------------------------------------------------------------- declaraciones

fn decl(name: &str, description: &str, parameters: Value) -> ToolDecl {
    ToolDecl { name: name.into(), description: description.into(), parameters }
}

const EXPLAIN_DO: &str = "Una frase corta de lo que vas a hacer.";

pub const TASKS_TOOL_DESCRIPTION: &str = "Habilidad fija para las tareas y recordatorios de esta persona. Un recordatorio es una tarea sin acción; \
una tarea puede además abrir un programa, correr un comando o pedirle a la IA que ejecute lo escrito (accionTipo ia). listar muestra los pendientes. \
crear guarda uno nuevo con título, nota, fecha, hora y cómo se repite. \
En una llamada de voz, si la persona no dijo cómo ejecutarla, no llames crear: primero pregúntale si quiere que te encargues de todo (accionTipo ia), que solo le avises (ninguna), que abras un programa o que corras un comando, y espera. \
editar cambia solo los campos que mandes. \
completar lo marca como hecho, reabrir lo vuelve pendiente y borrar quita uno solo. \
editar, completar, reabrir y borrar actúan sobre UNA sola tarea: manda su id exacto, que sale en listar. \
Si no tienes el id, llama listar primero. Nunca borres ni cambies otras tareas que la persona no nombró. \
La respuesta trae la fecha y hora de ahora y el id de cada tarea.";

pub const TIMER_TOOL_DESCRIPTION: &str = "Habilidad fija: un temporizador (cuenta regresiva) o un cronómetro. Solo puede haber uno activo a la vez; \
si ya hay uno, detenlo o dile a la persona antes de crear otro. estado dice cuánto falta o cuánto lleva. \
iniciar crea uno nuevo; pausar, reanudar y detener actúan sobre el activo. Al terminar la cuenta regresiva el programa avisa solo.";

pub const MEMORY_TOOL_DESCRIPTION: &str = "Habilidad fija: la memoria con la que aprendes de esta persona. Vive en su carpeta user (user/memoria) y no son sus notas. \
Úsala solo cuando la persona ya eligió que aprendas de él, o cuando lo dijo directo («aprende de mí», «en tu memoria»). \
Si dijo «toma nota», «anota» o «guarda esto» y no eligió, no la llames: pregúntale una sola vez si es una nota normal, una nota de reunión, o si quieres que aprendas de él. \
tipo preferencias es para gustos y rutinas; perfil para quién es; hechos para un dato estable. \
texto es una frase corta con lo que hay que recordar.";

pub const NOTES_TOOL_DESCRIPTION: &str = "Habilidad fija: las notas de esta persona (título, contenido, carpeta, fecha y hora), guardadas en su carpeta user. \
No es tu memoria ni el modo reunión. crear solo cuando ya eligió la nota normal. Si solo dijo «toma nota» o «anota esto», pregúntale antes, una sola vez, si es una nota normal, una nota de reunión, o si quieres que aprendas de él. \
mostrar abre sus notas en la isla para que las vea, con scroll, y ahí pueda ordenarlas, leerlas y borrarlas; úsala cuando pida ver o mostrar sus notas. \
Cada vez que usas esta herramienta la isla muestra las notas y resalta la que tocaste. \
cerrar quita ese panel de la isla: llámala primero cuando ya terminaste con las notas, la persona se despide o pide algo de otro tema. \
listar muestra títulos e ids ordenados por nombre (o por fecha). carpetas muestra las carpetas. \
buscar busca en todo el historial de notas y devuelve extractos; luego leer trae el texto completo de una. \
crear guarda una nota nueva, siempre bien formateada y ordenada (secciones, listas y negritas), nunca un bloque de texto corrido. editar cambia título, contenido, carpeta o fecha, o agrega texto al final con agregar. \
ordenar organiza muchas notas de una vez: cambios es una lista de {id, carpeta, titulo}. borrar quita una sola nota por su id.";

pub const MEETING_TOOL_DESCRIPTION: &str = "Habilidad fija: nota de reunión. No es la nota normal (esa va con gestionar_notas) ni la memoria (esa va con guardar_memoria). \
Si solo dijo toma nota, no la inicies: la pregunta es una sola y tiene tres opciones (nota normal, nota de reunión, o que aprendas de él). \
Llama iniciar con confirmado true solo si ya eligió la reunión; \
mientras dura no respondes ni a tu nombre. iniciar escucha el audio que suena en el PC (y el micrófono), \
lo transcribe por tramos y va anotando lo más importante en una nota nueva de la carpeta Reuniones. \
detener deja de escuchar y escribe el resumen final con decisiones y pendientes. estado dice cómo va.";

pub fn tasks_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "accion": {"type": "string", "enum": ["listar", "crear", "editar", "completar", "reabrir", "borrar"]},
            "id": {"type": "string", "description": "Id de la tarea, sale en listar. Para editar, completar, reabrir o borrar."},
            "buscar": {"type": "string", "description": "Parte del título, si no tienes el id."},
            "titulo": {"type": "string", "description": "Título corto de la tarea."},
            "nota": {"type": "string", "description": "Nota o detalle de la tarea."},
            "fecha": {"type": "string", "description": "AAAA-MM-DD. Día del aviso, o desde cuándo empieza si se repite."},
            "hora": {"type": "string", "description": "HH:MM en 24 horas."},
            "repetir": {
                "type": "string",
                "enum": ["una", "diario", "semana", "mes", "cron"],
                "description": "una vez, todos los días, algunos días de la semana, algunos días del mes o una expresión cron."
            },
            "dias": {"type": "array", "items": {"type": "integer"}, "description": "Con semana: 1 lunes ... 7 domingo."},
            "diasMes": {"type": "array", "items": {"type": "integer"}, "description": "Con mes: días del 1 al 31."},
            "cron": {"type": "string", "description": "Con cron: minuto hora día-del-mes mes día-de-la-semana."},
            "accionTipo": {
                "type": "string",
                "enum": ["ninguna", "programa", "cmd", "ia"],
                "description": "ninguna = recordatorio (solo avisa). programa, cmd o ia = tarea (hace algo al avisar). ia lee lo escrito y lo ejecuta."
            },
            "accionValor": {"type": "string", "description": "Ruta o nombre del programa, el comando de cmd, o lo que la IA debe leer y ejecutar."},
            "activa": {"type": "boolean", "description": "false para pausar los avisos."},
            "todas": {"type": "boolean", "description": "Con listar: también las hechas."},
            "explanation": {"type": "string", "description": EXPLAIN_DO}
        },
        "required": ["accion", "explanation"]
    })
}

pub fn timer_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "accion": {"type": "string", "enum": ["estado", "iniciar", "pausar", "reanudar", "detener"]},
            "tipo": {"type": "string", "enum": ["temporizador", "cronometro"], "description": "temporizador cuenta hacia atrás; cronometro cuenta hacia adelante."},
            "horas": {"type": "number"},
            "minutos": {"type": "number"},
            "segundos": {"type": "number"},
            "titulo": {"type": "string", "description": "Para qué es, corto. Opcional."},
            "nota": {"type": "string", "description": "Nota que se muestra al terminar. Opcional."},
            "explanation": {"type": "string", "description": EXPLAIN_DO}
        },
        "required": ["accion", "explanation"]
    })
}

pub fn memory_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "tipo": {
                "type": "string",
                "enum": ["preferencias", "perfil", "hechos"],
                "description": "preferencias = gustos y rutinas. perfil = quién es. hechos = un dato estable."
            },
            "texto": {"type": "string", "description": "La frase que queda en la memoria."},
            "explanation": {"type": "string", "description": "Una frase corta de lo que vas a guardar."}
        },
        "required": ["tipo", "texto", "explanation"]
    })
}

pub fn notes_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "accion": {"type": "string", "enum": ["mostrar", "cerrar", "listar", "carpetas", "buscar", "leer", "crear", "editar", "ordenar", "borrar"]},
            "id": {"type": "string", "description": "Id de la nota, sale en listar o buscar."},
            "buscar": {"type": "string", "description": "Parte del título si no tienes el id."},
            "consulta": {"type": "string", "description": "Con buscar: qué buscar en el historial de notas."},
            "titulo": {"type": "string"},
            "contenido": {
                "type": "string",
                "description": "Texto completo de la nota, bien formateado: ## para secciones, - para listas, 1. para pasos, **negrita** para lo clave, párrafos cortos separados por una línea en blanco (también vale HTML simple). Se guarda como HTML con formato. Con editar reemplaza todo el contenido."
            },
            "agregar": {"type": "string", "description": "Con editar: texto con el mismo formato que se agrega al final sin borrar lo que había."},
            "carpeta": {"type": "string", "description": "Carpeta o tema para ordenarla. Con listar: solo esa carpeta."},
            "fecha": {"type": "string", "description": "AAAA-MM-DD HH:MM. Si no la dicen, queda la de ahora."},
            "orden": {"type": "string", "enum": ["nombre", "fecha"], "description": "Con listar."},
            "desde": {"type": "integer", "description": "Con leer: desde qué carácter seguir leyendo una nota larga."},
            "cambios": {
                "type": "array",
                "description": "Con ordenar: lista de cambios.",
                "items": {
                    "type": "object",
                    "properties": {"id": {"type": "string"}, "carpeta": {"type": "string"}, "titulo": {"type": "string"}},
                    "required": ["id"]
                }
            },
            "explanation": {"type": "string", "description": EXPLAIN_DO}
        },
        "required": ["accion", "explanation"]
    })
}

pub fn meeting_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "accion": {"type": "string", "enum": ["iniciar", "detener", "estado"]},
            "titulo": {"type": "string", "description": "Nombre de la reunión. Opcional."},
            "microfono": {"type": "boolean", "description": "false para escuchar solo el audio del PC. Por defecto también el micrófono."},
            "confirmado": {
                "type": "boolean",
                "description": "Con iniciar: true solo si la persona ya eligió la nota de reunión, no la nota normal ni que aprendas de él."
            },
            "explanation": {"type": "string", "description": EXPLAIN_DO}
        },
        "required": ["accion", "explanation"]
    })
}

#[cfg(windows)]
fn shell_decl() -> ToolDecl {
    decl(
        SHELL_TOOL,
        "Ejecuta PowerShell en el PC Windows del usuario y devuelve la salida real. \
Úsala para ver archivos, crear carpetas, escribir archivos, consultar el sistema \
y cualquier otra acción en el equipo. Cada llamada es un proceso nuevo.",
        shell_schema("Script de PowerShell. Puede tener varias líneas."),
    )
}

#[cfg(target_os = "macos")]
fn shell_decl() -> ToolDecl {
    decl(
        SHELL_TOOL,
        "Ejecuta comandos de zsh en el Mac del usuario y devuelve la salida real. \
Úsala para ver archivos, crear carpetas, escribir archivos, consultar el sistema \
y cualquier otra acción en el equipo. Cada llamada es un proceso nuevo. \
Para manejar apps o ajustes del Mac puedes usar osascript (AppleScript).",
        shell_schema("Script de zsh para macOS. Puede tener varias líneas."),
    )
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn shell_decl() -> ToolDecl {
    decl(
        SHELL_TOOL,
        "Ejecuta comandos de bash en el PC Linux del usuario y devuelve la salida real. \
Úsala para ver archivos, crear carpetas, escribir archivos, consultar el sistema \
y cualquier otra acción en el equipo. Cada llamada es un proceso nuevo.",
        shell_schema("Script de bash para Linux. Puede tener varias líneas."),
    )
}

fn shell_schema(command_desc: &str) -> Value {
    json!({
        "type": "object",
        "properties": {
            "command": {"type": "string", "description": command_desc},
            "explanation": {"type": "string", "description": "Una frase corta en español de lo que va a hacer."},
            "working_directory": {"type": "string", "description": "Carpeta donde corre el comando. Vacío para seguir en la actual."}
        },
        "required": ["command", "explanation"]
    })
}

#[cfg(windows)]
const DESK_READ: &str = "Ruta. Escritorio\\archivo.docx es el Escritorio.";
#[cfg(not(windows))]
const DESK_READ: &str = "Ruta. Escritorio/archivo.docx es el Escritorio.";
#[cfg(windows)]
const DESK_WRITE: &str = "Ruta de destino. Para el Escritorio: Escritorio\\nombre.docx.";
#[cfg(not(windows))]
const DESK_WRITE: &str = "Ruta de destino. Para el Escritorio: Escritorio/nombre.docx.";

/// Descripción de `colgar_llamada` (la de la llamada en vivo).
pub const HANGUP_DESCRIPTION: &str = "Cuelga esta llamada. Úsala cuando la persona se despide o dice que ya no te necesita. \
Primero despídete en una frase corta y en ese mismo turno llama esta herramienta. \
No la uses si solo dice gracias, ok, o si sigue pidiendo algo.";

/// `call = true` cuando es para una llamada de voz en tiempo real (añade `colgar_llamada`).
pub fn declarations(call: bool) -> Vec<ToolDecl> {
    let mut out = vec![
        shell_decl(),
        decl(
            SEARCH_TOOL,
            "Busca en internet y devuelve títulos, enlaces y un resumen de cada resultado. \
Úsala para noticias, precios, clima, lugares y cualquier dato que pueda estar desactualizado.",
            json!({
                "type": "object",
                "properties": {
                    "consulta": {"type": "string", "description": "Qué buscar, en una frase corta."},
                    "explanation": {"type": "string", "description": "Una frase corta en español de lo que va a buscar."}
                },
                "required": ["consulta", "explanation"]
            }),
        ),
        decl(
            SCREEN_TOOL,
            "Habilidad fija del programa, no un script de user. Toma el control del mouse y el \
teclado para hacer una tarea en la pantalla. Mira la pantalla, desliza el puntero \
naranja hasta cada punto, hace clic, escribe y comprueba el resultado. Al terminar \
suelta el mouse y devuelve el puntero normal. Devuelve ok y un resumen de lo que pasó.",
            json!({
                "type": "object",
                "properties": {
                    "tarea": {"type": "string", "description": "La tarea completa, por ejemplo: en el campo de búsqueda que dice soft, borra el texto y escribe prueba."},
                    "explanation": {"type": "string", "description": "Una frase corta de lo que va a hacer."}
                },
                "required": ["tarea", "explanation"]
            }),
        ),
        decl(
            CAMERA_TOOL,
            "Controlas la cámara elegida en Ajustes. Tú decides si la prendes, si miras \
lo que pasa ahora o si la apagas. prender la deja encendida y no toma foto. \
mirar toma una imagen de ese instante y la deja encendida. apagar la apaga. \
No se apaga sola.",
            json!({
                "type": "object",
                "properties": {
                    "accion": {
                        "type": "string",
                        "enum": ["prender", "mirar", "apagar"],
                        "description": "prender la enciende, mirar toma lo que se ve ahora, apagar la apaga."
                    },
                    "explanation": {"type": "string", "description": "Una frase corta de por qué lo haces."}
                },
                "required": ["accion", "explanation"]
            }),
        ),
        decl(
            "leer_archivo",
            "Lee un archivo de texto o un .docx y devuelve el contenido con números de línea. \
Esos números no son del archivo. Si la ruta es una carpeta, lista lo que hay. \
Úsala en vez de la terminal para ver un archivo.",
            json!({
                "type": "object",
                "properties": {
                    "ruta": {"type": "string", "description": DESK_READ},
                    "inicio": {"type": "integer", "description": "Primera línea, desde 1."},
                    "limite": {"type": "integer", "description": "Cuántas líneas. Por defecto 200."},
                    "explanation": {"type": "string", "description": "Una frase corta de lo que vas a leer."}
                },
                "required": ["ruta", "explanation"]
            }),
        ),
        decl(
            "escribir_archivo",
            "Crea o reemplaza un archivo con el texto completo. Si la ruta termina en .docx, \
crea un Word sin abrir Word. No uses SaveAs. Si el archivo ya existe, léelo antes. \
No envíes contenido vacío.",
            json!({
                "type": "object",
                "properties": {
                    "ruta": {"type": "string", "description": DESK_WRITE},
                    "contenido": {"type": "string", "description": "Texto completo del archivo, sin números de línea."},
                    "explanation": {"type": "string", "description": "Una frase corta de lo que vas a guardar."}
                },
                "required": ["ruta", "contenido", "explanation"]
            }),
        ),
        decl(
            "editar_archivo",
            "Cambia un trozo exacto de un archivo. buscar tiene que aparecer una sola vez, \
copiado del archivo sin los números de línea. Prefiere esto a reescribir el archivo.",
            json!({
                "type": "object",
                "properties": {
                    "ruta": {"type": "string", "description": "Ruta del archivo."},
                    "buscar": {"type": "string", "description": "Texto exacto que está hoy en el archivo."},
                    "reemplazar": {"type": "string", "description": "Texto que lo sustituye. Vacío para borrarlo."},
                    "explanation": {"type": "string", "description": "Una frase corta del cambio."}
                },
                "required": ["ruta", "buscar", "reemplazar", "explanation"]
            }),
        ),
        decl(
            "buscar_archivos",
            "Busca archivos por nombre o por el texto que contienen, o lista una carpeta. \
Úsala en vez de dir, ls o find.",
            json!({
                "type": "object",
                "properties": {
                    "consulta": {"type": "string", "description": "Nombre o texto. Vacío si modo es carpeta."},
                    "ruta": {"type": "string", "description": "Dónde buscar. Vacío es la carpeta del usuario. Escritorio es el Escritorio."},
                    "modo": {"type": "string", "enum": ["nombre", "contenido", "carpeta"], "description": "nombre, contenido o carpeta."},
                    "explanation": {"type": "string", "description": "Una frase corta de lo que buscas."}
                },
                "required": ["explanation"]
            }),
        ),
        decl(
            "analizar_archivo",
            "Habilidad fija para entender cualquier archivo de una vez: Word, Excel, PowerPoint, PDF, \
CSV, JSON, código, texto, OpenDocument, zip, imágenes, audio y video. Devuelve el tipo, \
el peso, un resumen de su estructura y el contenido. Úsala apenas llegue un archivo \
adjunto y antes de responder sobre él. No abras el archivo con la terminal.",
            json!({
                "type": "object",
                "properties": {
                    "ruta": {"type": "string", "description": "Ruta exacta del archivo."},
                    "pregunta": {"type": "string", "description": "Qué quiere saber la persona del archivo. Vacío para un análisis general."},
                    "parte": {"type": "integer", "description": "Parte del contenido cuando es largo, desde 1."},
                    "explanation": {"type": "string", "description": "Una frase corta de lo que vas a analizar."}
                },
                "required": ["ruta", "explanation"]
            }),
        ),
        decl(TASKS_TOOL, TASKS_TOOL_DESCRIPTION, tasks_schema()),
        decl("gestionar_temporizador", TIMER_TOOL_DESCRIPTION, timer_schema()),
        decl("gestionar_notas", NOTES_TOOL_DESCRIPTION, notes_schema()),
        decl("guardar_memoria", MEMORY_TOOL_DESCRIPTION, memory_schema()),
        decl("tomar_nota_reunion", MEETING_TOOL_DESCRIPTION, meeting_schema()),
        decl(
            "ir_a_isla",
            "Habilidad fija. Activa la isla dinámica y te coloca ahí, ocultando la ventana grande. \
Úsala solo cuando la persona pide que te vayas a la isla, que la actives o que te quedes arriba. \
No la uses para otras tareas ni para mostrar notas o recordatorios.",
            json!({
                "type": "object",
                "properties": {"explanation": {"type": "string", "description": EXPLAIN_DO}},
                "required": ["explanation"]
            }),
        ),
    ];
    if call {
        out.push(decl(
            HANGUP_TOOL,
            HANGUP_DESCRIPTION,
            json!({
                "type": "object",
                "properties": {"explanation": {"type": "string", "description": "Por qué cuelgas, en una frase corta."}},
                "required": ["explanation"]
            }),
        ));
    }
    out
}

/// Texto para el prompt de sistema con las herramientas propias de `user/herramientas`
/// (equivale a `tools_text()` de Python).
pub fn tools_text() -> String {
    let dir = crate::paths::tools_dir();
    let _ = std::fs::create_dir_all(&dir);
    let mut found: Vec<String> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| !n.starts_with('.'))
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    let mut lines = vec![
        format!(
            "Tus herramientas propias viven en {}. Esa carpeta es para las que la persona te pide crear: créalas, mejóralas y reutilízalas.",
            dir.display()
        ),
        "No guardes ahí las habilidades fijas del programa, como controlar la pantalla, el mouse o el teclado.".to_string(),
        "Si ya hay un script que sirve, úsalo. Si no hay, avisa que vas a crear una herramienta, créala ahí, pruébala y déjala para la próxima.".to_string(),
    ];
    if found.is_empty() {
        lines.push("Todavía no has creado ninguna.".into());
    } else {
        lines.push("Herramientas que ya tienes:".into());
        lines.extend(found.into_iter().map(|n| format!("- {n}")));
    }
    lines.join("\n")
}

// ---------------------------------------------------------------- vista previa

pub fn preview(name: &str, args: &Value, cwd: &str) -> (String, String, String) {
    if is_file_tool(name) {
        return (first_non_empty(args, &["ruta", "consulta"]), {
            let e = arg_str(args, "explanation");
            if e.is_empty() { "Trabajando con un archivo".into() } else { e }
        }, String::new());
    }
    if let Some(default) = fixed_default(name) {
        let e = arg_str(args, "explanation");
        return (
            first_non_empty(args, &["titulo", "consulta", "buscar", "accion"]),
            if e.is_empty() { default.into() } else { e },
            String::new(),
        );
    }
    let or = |d: &str| {
        let e = arg_str(args, "explanation");
        if e.is_empty() { d.to_string() } else { e }
    };
    match name {
        HANGUP_TOOL => (String::new(), or("Colgando la llamada"), String::new()),
        CAMERA_TOOL => (String::new(), or("Mirando por la cámara"), String::new()),
        SEARCH_TOOL => (arg_str(args, "consulta"), or("Buscando en internet"), String::new()),
        SCREEN_TOOL => (arg_str(args, "tarea"), or("Tomando el control de la pantalla"), String::new()),
        _ => (
            first_non_empty(args, &["command", "script"]),
            or(SHELL_DEFAULT_EXPLANATION),
            shell::resolve_cwd(&arg_str(args, "working_directory"), cwd),
        ),
    }
}

// ---------------------------------------------------------------- ejecución

fn ui_of(ok: bool, stdout: String, stderr: String, cwd: String, command: String, explanation: String) -> Value {
    json!({
        "ok": ok,
        "exit_code": if ok { 0 } else { 1 },
        "stdout": stdout,
        "stderr": stderr,
        "cwd": cwd,
        "command": command,
        "explanation": explanation,
    })
}

async fn run_fixed(name: &str, args: &Value) -> Value {
    match name {
        "ir_a_isla" => crate::api::island::go_to_island(args).await,
        TASKS_TOOL => crate::api::tasks::tool(args).await,
        "gestionar_temporizador" => crate::api::timer::tool(args).await,
        "gestionar_notas" => crate::api::notes::tool(args).await,
        "guardar_memoria" => crate::memory::save_memory(args).await,
        "tomar_nota_reunion" => crate::api::meeting::tool(args).await,
        _ => json!({"ok": false, "texto": format!("Falló {name}: herramienta desconocida")}),
    }
}

pub async fn execute(name: &str, args: Value, cwd: &str, session_id: &str, on_step: Option<StepFn>) -> (Value, String, Value) {
    if is_file_tool(name) {
        let found = files::run(name, &args, cwd).await;
        let explanation = explanation_or(&args, "Trabajando con un archivo");
        let ok = found.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
        let text = {
            let t = arg_str(&found, "texto");
            if t.is_empty() { arg_str(&found, "error") } else { t }
        };
        let ui = ui_of(
            ok,
            clip_chars(&text, 8000),
            if ok { String::new() } else { clip_chars(&text, 1000) },
            arg_str(&found, "ruta"),
            first_non_empty(&args, &["ruta", "consulta"]),
            explanation,
        );
        return (found, cwd.to_string(), ui);
    }
    if let Some(default) = fixed_default(name) {
        let found = run_fixed(name, &args).await;
        // tareas y notas ya avisan a la isla (OpenIslandTasks / OpenIslandNotes / CloseIslandNotes).
        let explanation = explanation_or(&args, default);
        let ok = found.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
        let text = arg_str(&found, "texto");
        let ui = ui_of(
            ok,
            clip_chars(&text, 4000),
            if ok { String::new() } else { text },
            String::new(),
            arg_str(&args, "accion"),
            explanation,
        );
        return (found, cwd.to_string(), ui);
    }
    match name {
        HANGUP_TOOL => {
            let explanation = explanation_or(&args, "Colgando la llamada");
            let payload = json!({"ok": true, "nota": "La llamada se cierra ahora. No digas nada más."});
            let ui = ui_of(true, "Llamada colgada.".into(), String::new(), String::new(), String::new(), explanation);
            (payload, cwd.to_string(), ui)
        }
        CAMERA_TOOL => {
            let (payload, ui) = crate::api::realtime::camera_tool(&args).await;
            (payload, cwd.to_string(), ui)
        }
        SCREEN_TOOL => {
            let (payload, ui) = screen::screen_result(&args, on_step).await;
            (payload, cwd.to_string(), ui)
        }
        SEARCH_TOOL => {
            let query = arg_str(&args, "consulta").trim().to_string();
            let explanation = explanation_or(&args, "Buscando en internet");
            let found = search::search_web(&query).await;
            let ok = found.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
            let ui = ui_of(
                ok,
                arg_str(&found, "texto"),
                if ok { String::new() } else { arg_str(&found, "error") },
                String::new(),
                query,
                explanation,
            );
            (found, cwd.to_string(), ui)
        }
        _ => {
            let command = first_non_empty(&args, &["command", "script"]).trim().to_string();
            let explanation = {
                let e = arg_str(&args, "explanation").trim().to_string();
                if e.is_empty() { SHELL_DEFAULT_EXPLANATION.to_string() } else { e }
            };
            let requested = shell::resolve_cwd(&arg_str(&args, "working_directory"), cwd);
            let mut new_cwd = cwd.to_string();
            let result = if command.is_empty() {
                shell::result(false, 1, "", "El comando llegó vacío.", cwd, false)
            } else if !std::path::Path::new(&requested).is_dir() {
                shell::result(false, 1, "", &format!("No existe la carpeta: {requested}"), &requested, false)
            } else {
                new_cwd = requested.clone();
                shell::run_shell(&command, &requested, session_id).await
            };
            let payload = json!({
                "ok": result["ok"],
                "exit_code": result["exit_code"],
                "stdout": result["stdout"],
                "stderr": result["stderr"],
                "cwd": result["cwd"],
            });
            let mut ui = payload.clone();
            ui["command"] = Value::String(command);
            ui["explanation"] = Value::String(explanation);
            (payload, new_cwd, ui)
        }
    }
}

/// Mata los procesos lanzados por esa sesión. Devuelve cuántos paró.
/// También suelta el mouse si `controlar_pantalla` lo tenía.
pub fn stop_jobs(session_id: &str) -> usize {
    shell::stop_jobs(session_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declarations_are_json_schema() {
        let d = declarations(true);
        assert!(d.iter().any(|t| t.name == HANGUP_TOOL));
        assert!(!declarations(false).iter().any(|t| t.name == HANGUP_TOOL));
        for t in d {
            assert_eq!(t.parameters["type"], "object", "{}", t.name);
            assert!(t.parameters["required"].is_array());
        }
    }

    #[test]
    fn preview_shapes() {
        let (c, e, _) = preview("buscar_internet", &json!({"consulta": "clima"}), "/");
        assert_eq!((c.as_str(), e.as_str()), ("clima", "Buscando en internet"));
        let (c, e, _) = preview("gestionar_notas", &json!({"accion": "listar"}), "/");
        assert_eq!((c.as_str(), e.as_str()), ("listar", "Revisando tus notas"));
    }

    #[test]
    fn args() {
        assert_eq!(arg_int(&json!({"a": 3.0}), "a", 1), 3);
        assert_eq!(arg_int(&json!({"a": "7"}), "a", 1), 7);
        assert_eq!(arg_int(&json!({}), "a", 200), 200);
    }
}
