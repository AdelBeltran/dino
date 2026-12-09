import { AnimatePresence, motion } from "framer-motion";
import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { MASCOTS, asMascot, nameOf, type MascotId } from "./mascots";
import { asLang, mascotTagline, osCopy, type Lang } from "./i18n";
import { LocalCatalog, asPiece, emptyPiece, sizeBucket, sizeOptions, type CatalogAction, type LocalPiece, type SizeBucket } from "./LocalCatalog";
import { Mascot } from "./Mascot";
import { ServerFinder } from "./ServerFinder";
import { termsText } from "./terms";

type Step = "idioma" | "mascota" | "ruta" | "proveedor" | "claves" | "local" | "microfono" | "camara" | "registro" | "terminos" | "bienvenida";
type Route = "" | "nube" | "local";

const REGISTRO_URL = "https://ia.softwcloud.com/dino/api/registro.php";

const COPY = {
  es: {
    progress: "Paso {n} de {total}",
    back: "Atrás",
    next: "Continuar",
    finish: "Empezar",
    langTitle: "Elige tu idioma",
    langNote: "Así te hablará el asistente desde el primer día.",
    mascotTitle: "Elige tu asistente",
    mascotNote: "Cada uno tiene su nombre, su cara y sus colores. Para despertarlo, di su nombre.",
    routeTitle: "Conecta tu inteligencia",
    routeNote: "Elige dónde va a pensar el asistente. En la nube es lo más fácil. En este PC no hace falta una clave.",
    routeCloud: "En la nube",
    routeReco: "Recomendado",
    routeCloudTitle: "Gemini, ChatGPT o Claude",
    routeCloudNote: "El asistente piensa en internet. Solo pegas una clave API y empiezas.",
    routeLocal: "En este PC",
    routeLocalTitle: "Qwen",
    routeLocalNote: "El asistente piensa aquí mismo, con un modelo descargado en este PC.",
    providerTitle: "¿Qué inteligencia usarás?",
    providerNote: "Elige una: Gemini, ChatGPT, Claude o tu propio servidor. En el siguiente paso te pedimos su clave.",
    keysTitle: "Tu clave",
    keysNote: "Pégala aquí. La comprobamos antes de seguir.",
    gemini: "Gemini",
    openai: "ChatGPT",
    chatModel: "Modelo de chat",
    callModel: "Modelo de llamada",
    keyGemini: "Clave API de Gemini",
    keyOpenai: "Clave API de ChatGPT",
    anthropic: "Claude",
    keyAnthropic: "Clave API de Claude",
    server: "Tu servidor",
    serverSub: "OpenAI, Ollama o Anthropic",
    serverUrl: "Dirección del servidor",
    serverKey: "Clave (opcional)",
    serverKind: "Tipo de servidor",
    serverModel: "Modelo",
    serverModelHint: "Escribe el nombre del modelo",
    serverDetect: "Detectar modelos",
    serverDetecting: "Buscando modelos…",
    serverFound: "Encontré {n} modelos.",
    serverName: "Nombre para mostrar (opcional)",
    serverNeed: "Escribe la dirección de tu servidor.",
    catSize: "Tamaño",
    cloudPros: ["No descarga nada", "Respuestas más rápidas y precisas", "Necesita internet y una clave API"],
    localPros: ["No necesita clave API", "Funciona sin internet al terminar", "Descarga de 3.8 GB y 8 GB de RAM"],
    routePick: "Elegir",
    routePicked: "Elegido",
    show: "Mostrar",
    hide: "Ocultar",
    checking: "Comprobando…",
    check: "Comprobar y continuar",
    keysOk: "Clave lista. Encontré modelos disponibles.",
    localTitle: "Modelos en este PC",
    localNote: "Descarga el modelo de texto, la voz que lee y el oído que te escucha. Antes del texto, comprueba que este PC pueda con él.",
    localText: "Modelo de texto",
    localVoice: "Voz del asistente",
    localEar: "Oído para las llamadas",
    localCheck: "Comprobar requisitos",
    localDownload: "Descargar",
    localProgress: "{percent}% · {done} de {total}",
    localReady: "Listo",
    localNeed: "Cuando el de texto esté elegido y la voz y el oído estén descargados, puedes continuar.",
    localYes: "Este PC puede con {name}.",
    localNoRam: "Falta memoria para {name}.",
    localNoDisk: "Falta espacio en disco para {name}.",
    localFail: "No se pudo completar.",
    localPause: "Pausar",
    localResume: "Continuar",
    localCancel: "Cancelar",
    localDelete: "Borrar",
    localFromPc: "Ya está en tu PC · {app}",
    localUse: "Usar este",
    micTitle: "Configura el micrófono",
    micNote: "Lo usamos para llamarte por el nombre y hablar contigo. Si aún no tienes, puedes seguir sin él.",
    micAsk: "Permitir micrófono",
    micPick: "Micrófono",
    micDefault: "Predeterminado de Windows",
    micNone: "No tengo micrófono",
    micUse: "Usar un micrófono",
    micListen: "Habla un momento. Si las barras se mueven, el micrófono funciona.",
    micWarm: "Abriendo el micrófono…",
    micDenied: "Windows no dio permiso. Puedes concederlo en la configuración del sistema o continuar sin micrófono.",
    micEmpty: "No encontré micrófonos. Puedes continuar sin uno.",
    camTitle: "Configura la cámara",
    camNote: "Así Dino puede ver cuando se lo pidas. Si aún no tienes, puedes seguir sin ella.",
    camAsk: "Permitir cámara",
    camPick: "Cámara",
    camDefault: "Predeterminada de Windows",
    camNone: "No tengo una cámara",
    camUse: "Usar una cámara",
    camLook: "Si te ves en el recuadro, la cámara funciona.",
    camWarm: "Abriendo la cámara…",
    camDenied: "Windows no dio permiso. Puedes concederlo en la configuración del sistema o continuar sin cámara.",
    camEmpty: "No encontré cámaras. Puedes continuar sin una.",
    regTitle: "Tu registro",
    regNote: "Déjanos tus datos para activar Dino. Se envían cifrados a SoftwCloud.",
    regName: "Nombre",
    regPhone: "Teléfono",
    regEmail: "Correo",
    regSending: "Enviando…",
    regFail: "No pude enviar el registro. Revisa tu conexión e inténtalo de nuevo.",
    regNoNet: "No hay internet. Conéctate a una red e inténtalo de nuevo.",
    regOffline: "Parece que este PC está sin conexión. Activa internet y vuelve a enviar.",
    regTimeout: "La conexión tardó demasiado. Revisa tu internet e inténtalo otra vez.",
    regServer: "El servidor no respondió bien ({code}). Inténtalo en unos minutos.",
    regBlocked: "La red o el firewall bloqueó el envío. Revisa tu conexión o antivirus.",
    regNoPc: "No pude leer el identificador de este PC. Reinicia Dino e inténtalo de nuevo.",
    regSaveLocal: "El registro se envió, pero no pude guardarlo en este PC. Inténtalo otra vez.",
    regInvalid: "Completa nombre, teléfono y un correo válido.",
    regNeedName: "Falta el nombre (mínimo 2 letras).",
    regNeedPhone: "Falta un teléfono válido (7 a 18 dígitos; puedes usar + al inicio).",
    regNeedEmail: "Falta un correo válido (ejemplo: nombre@correo.com).",
    regHintTitle: "Para continuar corrige esto:",
    termsTitle: "Términos y condiciones",
    termsNote: "Léelos con calma. Para seguir tienes que aceptarlos.",
    termsAccept: "He leído y acepto los términos y condiciones",
    welcomeTitle: "Todo listo",
    welcomeNote: "Ya puedes empezar. {name} te espera en este PC.",
    welcomeBody: "Bienvenido. {name} ya vive en este PC: escríbele, llámalo o di su nombre para despertarlo.",
    saveFail: "No pude guardar.",
    checkFail: "No pude comprobar la clave.",
    finishFail: "No pude terminar la configuración.",
  },
  en: {
    progress: "Step {n} of {total}",
    back: "Back",
    next: "Continue",
    finish: "Get started",
    langTitle: "Choose your language",
    langNote: "This is how the assistant will speak to you from day one.",
    mascotTitle: "Choose your assistant",
    mascotNote: "Each one has its own name, face, and colors. To wake it, say its name.",
    routeTitle: "Connect your AI",
    routeNote: "Choose where the assistant thinks. The cloud is the easier start. On this PC you do not need a key.",
    routeCloud: "In the cloud",
    routeReco: "Recommended",
    routeCloudTitle: "Gemini, ChatGPT, or Claude",
    routeCloudNote: "The assistant thinks on the internet. Paste an API key and start.",
    routeLocal: "On this PC",
    routeLocalTitle: "Qwen",
    routeLocalNote: "The assistant thinks right here, with a model downloaded to this PC.",
    providerTitle: "Which AI will you use?",
    providerNote: "Pick one: Gemini, ChatGPT, Claude, or your own server. On the next step we ask for its key.",
    keysTitle: "Your key",
    keysNote: "Paste it here. We check it before continuing.",
    gemini: "Gemini",
    openai: "ChatGPT",
    chatModel: "Chat model",
    callModel: "Call model",
    keyGemini: "Gemini API key",
    keyOpenai: "ChatGPT API key",
    anthropic: "Claude",
    keyAnthropic: "Claude API key",
    server: "Your server",
    serverSub: "OpenAI, Ollama, or Anthropic",
    serverUrl: "Server address",
    serverKey: "Key (optional)",
    serverKind: "Server type",
    serverModel: "Model",
    serverModelHint: "Type the model name",
    serverDetect: "Detect models",
    serverDetecting: "Looking for models…",
    serverFound: "Found {n} models.",
    serverName: "Display name (optional)",
    serverNeed: "Type your server address.",
    catSize: "Size",
    cloudPros: ["Nothing to download", "Faster, more accurate answers", "Needs internet and an API key"],
    localPros: ["No API key needed", "Works offline once downloaded", "3.8 GB download and 8 GB of RAM"],
    routePick: "Choose",
    routePicked: "Chosen",
    show: "Show",
    hide: "Hide",
    checking: "Checking…",
    check: "Check and continue",
    keysOk: "Key ready. Available models were found.",
    localTitle: "Models on this PC",
    localNote: "Download the text model, the voice that reads, and the ear that listens. Before the text one, check that this PC can run it.",
    localText: "Text model",
    localVoice: "Assistant voice",
    localEar: "Ear for calls",
    localCheck: "Check requirements",
    localDownload: "Download",
    localProgress: "{percent}% · {done} of {total}",
    localReady: "Ready",
    localNeed: "When the text model is chosen and the voice and the ear are downloaded, you can continue.",
    localYes: "This PC can run {name}.",
    localNoRam: "Not enough memory for {name}.",
    localNoDisk: "Not enough disk space for {name}.",
    localFail: "It could not finish.",
    localPause: "Pause",
    localResume: "Continue",
    localCancel: "Cancel",
    localDelete: "Delete",
    localFromPc: "Already on your PC · {app}",
    localUse: "Use this",
    micTitle: "Set up the microphone",
    micNote: "We use it to hear your assistant’s name and talk with you. If you do not have one yet, you can continue without it.",
    micAsk: "Allow microphone",
    micPick: "Microphone",
    micDefault: "Windows default",
    micNone: "I do not have a microphone",
    micUse: "Use a microphone",
    micListen: "Say something. If the bars move, the microphone works.",
    micWarm: "Opening the microphone…",
    micDenied: "Windows did not grant permission. You can allow it in system settings or continue without a microphone.",
    micEmpty: "No microphones found. You can continue without one.",
    camTitle: "Set up the camera",
    camNote: "This is how Dino can see when you ask. If you do not have one yet, you can continue without it.",
    camAsk: "Allow camera",
    camPick: "Camera",
    camDefault: "Windows default",
    camNone: "I do not have a camera",
    camUse: "Use a camera",
    camLook: "If you can see yourself in the box, the camera works.",
    camWarm: "Opening the camera…",
    camDenied: "Windows did not grant permission. You can allow it in system settings or continue without a camera.",
    camEmpty: "No cameras found. You can continue without one.",
    regTitle: "Your registration",
    regNote: "Leave your details to activate Dino. They are sent encrypted to SoftwCloud.",
    regName: "Name",
    regPhone: "Phone",
    regEmail: "Email",
    regSending: "Sending…",
    regFail: "I could not send the registration. Check your connection and try again.",
    regNoNet: "There is no internet. Connect to a network and try again.",
    regOffline: "This PC looks offline. Turn on internet and send again.",
    regTimeout: "The connection took too long. Check your internet and try again.",
    regServer: "The server did not respond correctly ({code}). Try again in a few minutes.",
    regBlocked: "The network or firewall blocked the send. Check your connection or antivirus.",
    regNoPc: "I could not read this PC’s identifier. Restart Dino and try again.",
    regSaveLocal: "Registration was sent, but I could not save it on this PC. Try again.",
    regInvalid: "Enter a name, phone number, and a valid email.",
    regNeedName: "Name is missing (at least 2 letters).",
    regNeedPhone: "A valid phone number is missing (7 to 18 digits; + at the start is allowed).",
    regNeedEmail: "A valid email is missing (example: name@email.com).",
    regHintTitle: "To continue, fix this:",
    termsTitle: "Terms and conditions",
    termsNote: "Read them carefully. You must accept them to continue.",
    termsAccept: "I have read and accept the terms and conditions",
    welcomeTitle: "You are ready",
    welcomeNote: "You can start now. {name} is waiting on this PC.",
    welcomeBody: "Welcome. {name} now lives on this PC: write to it, call it, or say its name to wake it.",
    saveFail: "I couldn't save.",
    checkFail: "I couldn't check the key.",
    finishFail: "I couldn't finish setup.",
  },
  hi: {
    progress: "चरण {n} / {total}",
    back: "पीछे",
    next: "आगे",
    finish: "शुरू करें",
    langTitle: "अपनी भाषा चुनें",
    langNote: "सहायक पहले दिन से इसी भाषा में बात करेगा।",
    mascotTitle: "अपना सहायक चुनें",
    mascotNote: "हर एक का अपना नाम, चेहरा और रंग है। जगाने के लिए उसका नाम बोलें।",
    routeTitle: "अपनी AI जोड़ें",
    routeNote: "चुनें कि सहायक कहाँ सोचे। क्लाउड आसान है। इस PC पर कुंजी की ज़रूरत नहीं।",
    routeCloud: "क्लाउड में",
    routeReco: "अनुशंसित",
    routeCloudTitle: "Gemini, ChatGPT या Claude",
    routeCloudNote: "सहायक इंटरनेट पर सोचता है। बस API कुंजी चिपकाएँ और शुरू करें।",
    routeLocal: "इस PC पर",
    routeLocalTitle: "Qwen",
    routeLocalNote: "सहायक यहीं सोचता है, इस PC पर डाउनलोड किए मॉडल से।",
    providerTitle: "आप कौन-सी AI इस्तेमाल करेंगे?",
    providerNote: "एक चुनें: Gemini, ChatGPT, Claude या अपना सर्वर। अगले चरण में उसकी कुंजी माँगेंगे।",
    keysTitle: "आपकी कुंजी",
    keysNote: "यहाँ चिपकाएँ। आगे बढ़ने से पहले हम जाँचेंगे।",
    gemini: "Gemini",
    openai: "ChatGPT",
    chatModel: "चैट मॉडल",
    callModel: "कॉल मॉडल",
    keyGemini: "Gemini API कुंजी",
    keyOpenai: "ChatGPT API कुंजी",
    anthropic: "Claude",
    keyAnthropic: "Claude API कुंजी",
    server: "आपका सर्वर",
    serverSub: "OpenAI, Ollama या Anthropic",
    serverUrl: "सर्वर का पता",
    serverKey: "कुंजी (वैकल्पिक)",
    serverKind: "सर्वर का प्रकार",
    serverModel: "मॉडल",
    serverModelHint: "मॉडल का नाम लिखें",
    serverDetect: "मॉडल खोजें",
    serverDetecting: "मॉडल खोजे जा रहे हैं…",
    serverFound: "{n} मॉडल मिले।",
    serverName: "दिखाने का नाम (वैकल्पिक)",
    serverNeed: "अपने सर्वर का पता लिखें।",
    catSize: "आकार",
    cloudPros: ["कुछ डाउनलोड नहीं", "तेज़ और सटीक जवाब", "इंटरनेट और API कुंजी चाहिए"],
    localPros: ["API कुंजी नहीं चाहिए", "डाउनलोड के बाद बिना इंटरनेट चलता है", "3.8 GB डाउनलोड और 8 GB RAM"],
    routePick: "चुनें",
    routePicked: "चुना गया",
    show: "दिखाएँ",
    hide: "छिपाएँ",
    checking: "जाँच हो रही है…",
    check: "जाँचें और आगे बढ़ें",
    keysOk: "कुंजी तैयार है। उपलब्ध मॉडल मिले।",
    localTitle: "इस PC पर मॉडल",
    localNote: "टेक्स्ट मॉडल, पढ़ने वाली आवाज़ और सुनने वाला कान डाउनलोड करें। टेक्स्ट से पहले जाँचें कि यह PC चला सकता है।",
    localText: "टेक्स्ट मॉडल",
    localVoice: "असिस्टेंट की आवाज़",
    localEar: "कॉल के लिए कान",
    localCheck: "ज़रूरतें जाँचें",
    localDownload: "डाउनलोड",
    localProgress: "{percent}% · {total} में से {done}",
    localReady: "तैयार",
    localNeed: "जब टेक्स्ट मॉडल चुना हो और आवाज़ तथा कान डाउनलोड हों, तब आगे बढ़ें।",
    localYes: "यह PC {name} चला सकता है।",
    localNoRam: "{name} के लिए मेमोरी कम है।",
    localNoDisk: "{name} के लिए डिस्क जगह कम है।",
    localFail: "पूरा नहीं हो सका।",
    localPause: "रोकें",
    localResume: "जारी रखें",
    localCancel: "रद्द",
    localDelete: "हटाएँ",
    localFromPc: "पहले से आपके PC पर · {app}",
    localUse: "इसे चुनें",
    micTitle: "माइक्रोफ़ोन सेट करें",
    micNote: "नाम सुनने और बात करने के लिए। अगर अभी नहीं है, तो बिना माइक भी आगे बढ़ सकते हैं।",
    micAsk: "माइक्रोफ़ोन की अनुमति दें",
    micPick: "माइक्रोफ़ोन",
    micDefault: "विंडोज़ डिफ़ॉल्ट",
    micNone: "मेरे पास माइक्रोफ़ोन नहीं है",
    micUse: "माइक्रोफ़ोन इस्तेमाल करें",
    micListen: "कुछ बोलें। अगर बार हिलें, तो माइक काम कर रहा है।",
    micWarm: "माइक्रोफ़ोन खोला जा रहा है…",
    micDenied: "विंडोज़ ने अनुमति नहीं दी। सिस्टम सेटिंग में दें या बिना माइक आगे बढ़ें।",
    micEmpty: "कोई माइक्रोफ़ोन नहीं मिला। बिना माइक आगे बढ़ सकते हैं।",
    camTitle: "कैमरा सेट करें",
    camNote: "जब आप कहें, Dino देख सके। अगर अभी नहीं है, तो बिना कैमरा भी आगे बढ़ सकते हैं।",
    camAsk: "कैमरा की अनुमति दें",
    camPick: "कैमरा",
    camDefault: "विंडोज़ डिफ़ॉल्ट",
    camNone: "मेरे पास कैमरा नहीं है",
    camUse: "कैमरा इस्तेमाल करें",
    camLook: "अगर बॉक्स में आप दिखें, तो कैमरा काम कर रहा है।",
    camWarm: "कैमरा खोला जा रहा है…",
    camDenied: "विंडोज़ ने अनुमति नहीं दी। सिस्टम सेटिंग में दें या बिना कैमरा आगे बढ़ें।",
    camEmpty: "कोई कैमरा नहीं मिला। बिना कैमरा आगे बढ़ सकते हैं।",
    regTitle: "आपका पंजीकरण",
    regNote: "Dino सक्रिय करने के लिए अपना विवरण दें। SoftwCloud को एन्क्रिप्टेड भेजा जाता है।",
    regName: "नाम",
    regPhone: "फ़ोन",
    regEmail: "ईमेल",
    regSending: "भेजा जा रहा है…",
    regFail: "पंजीकरण नहीं भेजा जा सका। कनेक्शन जाँचें और फिर कोशिश करें।",
    regNoNet: "इंटरनेट नहीं है। नेटवर्क से जुड़ें और फिर कोशिश करें।",
    regOffline: "यह पीसी ऑफ़लाइन लगता है। इंटरनेट चालू करें और फिर भेजें।",
    regTimeout: "कनेक्शन बहुत देर लगा। इंटरनेट जाँचें और फिर कोशिश करें।",
    regServer: "सर्वर सही जवाब नहीं दिया ({code})। कुछ मिनट बाद कोशिश करें।",
    regBlocked: "नेटवर्क या फ़ायरवॉल ने भेजना रोका। कनेक्शन या एंटीवायरस जाँचें।",
    regNoPc: "इस पीसी का पहचानकर्ता नहीं मिला। Dino रीस्टार्ट करें और फिर कोशिश करें।",
    regSaveLocal: "पंजीकरण भेज दिया, पर इस पीसी पर सेव नहीं हो सका। फिर कोशिश करें।",
    regInvalid: "नाम, फ़ोन और सही ईमेल भरें।",
    regNeedName: "नाम चाहिए (कम से कम 2 अक्षर)।",
    regNeedPhone: "सही फ़ोन नंबर चाहिए (7 से 18 अंक; शुरू में + हो सकता है)।",
    regNeedEmail: "सही ईमेल चाहिए (उदाहरण: name@email.com)।",
    regHintTitle: "आगे बढ़ने के लिए यह ठीक करें:",
    termsTitle: "नियम और शर्तें",
    termsNote: "ध्यान से पढ़ें। आगे बढ़ने के लिए स्वीकार करना ज़रूरी है।",
    termsAccept: "मैंने नियम और शर्तें पढ़ लीं और स्वीकार करता/करती हूँ",
    welcomeTitle: "सब तैयार है",
    welcomeNote: "अब शुरू कर सकते हैं। {name} इस पीसी पर आपका इंतज़ार कर रहा है।",
    welcomeBody: "स्वागत है। {name} अब इस पीसी पर है: लिखें, कॉल करें या जगाने के लिए उसका नाम बोलें।",
    saveFail: "सेव नहीं हो सका।",
    checkFail: "कुंजी जाँच नहीं हो सकी।",
    finishFail: "सेटअप पूरा नहीं हो सका।",
  },
} as const;

function RadioMark() {
  return (
    <span className="setup-check" aria-hidden="true">
      <svg viewBox="0 0 20 20">
        <path d="M5.6 10.3 8.6 13.2 14.4 7.2" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round" />
      </svg>
    </span>
  );
}

function CloudIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path
        fill="currentColor"
        d="M7.2 18.5h9.2a3.9 3.9 0 0 0 .5-7.76 5.4 5.4 0 0 0-10.4-1.15A3.35 3.35 0 0 0 7.2 18.5z"
      />
    </svg>
  );
}

function PcIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <rect x="3.2" y="4.2" width="17.6" height="11.2" rx="2" fill="none" stroke="currentColor" strokeWidth="1.7" />
      <path d="M8 19.8h8M12 15.4v4.4" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" />
    </svg>
  );
}

function GeminiLogo() {
  return (
    <svg className="setup-logo" viewBox="0 0 24 24" aria-hidden="true">
      <defs>
        <linearGradient id="setup-gemini-mark" x1="0" y1="24" x2="24" y2="0" gradientUnits="userSpaceOnUse">
          <stop offset="0" stopColor="#4b90ff" />
          <stop offset="0.52" stopColor="#9b72cb" />
          <stop offset="1" stopColor="#d96570" />
        </linearGradient>
      </defs>
      <path
        fill="url(#setup-gemini-mark)"
        d="M11.04 19.32Q12 21.51 12 24q0-2.49.93-4.68.96-2.19 2.58-3.81t3.81-2.55Q21.51 12 24 12q-2.49 0-4.68-.93a12.3 12.3 0 0 1-3.81-2.58 12.3 12.3 0 0 1-2.58-3.81Q12 2.49 12 0q0 2.49-.96 4.68-.93 2.19-2.55 3.81a12.3 12.3 0 0 1-3.81 2.58Q2.49 12 0 12q2.49 0 4.68.96 2.19.93 3.81 2.55t2.55 3.81"
      />
    </svg>
  );
}

function ChatGptLogo() {
  return (
    <svg className="setup-logo chatgpt" viewBox="0 0 24 24" aria-hidden="true">
      <path
        fill="#10A37F"
        d="M22.2819 9.8211a5.9847 5.9847 0 0 0-.5157-4.9108 6.0462 6.0462 0 0 0-6.5098-2.9A6.0651 6.0651 0 0 0 4.9807 4.1818a5.9847 5.9847 0 0 0-3.9977 2.9 6.0462 6.0462 0 0 0 .7427 7.0966 5.98 5.98 0 0 0 .511 4.9107 6.051 6.051 0 0 0 6.5146 2.9001A5.9847 5.9847 0 0 0 13.2599 24a6.0557 6.0557 0 0 0 5.7718-4.2058 5.9894 5.9894 0 0 0 3.9977-2.9001 6.0557 6.0557 0 0 0-.7475-7.0729zm-9.022 12.6081a4.4755 4.4755 0 0 1-2.8764-1.0408l.1419-.0804 4.7783-2.7582a.7948.7948 0 0 0 .3927-.6813v-6.7369l2.02 1.1686a.071.071 0 0 1 .038.052v5.5826a4.504 4.504 0 0 1-4.4945 4.4944zm-9.6607-4.1254a4.4708 4.4708 0 0 1-.5346-3.0137l.142.0852 4.783 2.7582a.7712.7712 0 0 0 .7806 0l5.8428-3.3685v2.3324a.0804.0804 0 0 1-.0332.0615L9.74 19.9502a4.4992 4.4992 0 0 1-6.1408-1.6464zM2.3408 7.8956a4.485 4.485 0 0 1 2.3655-1.9728V11.6a.7664.7664 0 0 0 .3879.6765l5.8144 3.3543-2.0201 1.1685a.0757.0757 0 0 1-.071 0l-4.8303-2.7865A4.504 4.504 0 0 1 2.3408 7.872zm16.5963 3.8558L13.1038 8.364 15.1192 7.2a.0757.0757 0 0 1 .071 0l4.8303 2.7913a4.4944 4.4944 0 0 1-.6765 8.1042v-5.6772a.79.79 0 0 0-.407-.667zm2.0107-3.0231l-.142-.0852-4.7735-2.7818a.7759.7759 0 0 0-.7854 0L9.409 9.2297V6.8974a.0662.0662 0 0 1 .0284-.0615l4.8303-2.7866a4.4992 4.4992 0 0 1 6.6802 4.66zM8.3065 12.863l-2.02-1.1638a.0804.0804 0 0 1-.038-.0567V6.0742a4.4992 4.4992 0 0 1 7.3757-3.4537l-.142.0805L8.704 5.459a.7948.7948 0 0 0-.3927.6813zm1.0976-2.3654l2.602-1.4998 2.6069 1.4998v2.9994l-2.5974 1.4997-2.6067-1.4997Z"
      />
    </svg>
  );
}

function ClaudeLogo() {
  return (
    <svg className="setup-logo claude" viewBox="0 0 24 24" aria-hidden="true">
      <path
        fill="#D97757"
        d="M12 1.6c.5 0 .9.4.9.9v6.3l3.9-5c.3-.4.9-.5 1.3-.2.4.3.5.9.2 1.3l-3.9 5 6-2.1c.5-.2 1 .1 1.2.6.2.5-.1 1-.6 1.2l-6 2.1 6.1 1.6c.5.1.8.6.7 1.1-.1.5-.6.8-1.1.7l-6.1-1.6 3.6 5.2c.3.4.2 1-.2 1.3-.4.3-1 .2-1.3-.2l-3.6-5.2-.2 6.3c0 .5-.4.9-.9.9s-.9-.4-.9-.9l.2-6.3-4 4.9c-.3.4-.9.5-1.3.1-.4-.3-.5-.9-.1-1.3l4-4.9-6.1 1.9c-.5.2-1-.1-1.2-.6-.2-.5.1-1 .6-1.2l6.1-1.9-6-1.8c-.5-.1-.8-.7-.6-1.2.1-.5.7-.8 1.2-.6l6 1.8-3.8-5.1c-.3-.4-.2-1 .2-1.3.4-.3 1-.2 1.3.2l3.8 5.1V2.5c0-.5.4-.9.9-.9Z"
      />
    </svg>
  );
}

function ServerLogo() {
  return (
    <svg className="setup-logo server" viewBox="0 0 24 24" aria-hidden="true">
      <rect x="3.5" y="3.8" width="17" height="6.6" rx="1.8" fill="none" stroke="currentColor" strokeWidth="1.6" />
      <rect x="3.5" y="13.6" width="17" height="6.6" rx="1.8" fill="none" stroke="currentColor" strokeWidth="1.6" />
      <circle cx="7.2" cy="7.1" r="1" fill="currentColor" />
      <circle cx="7.2" cy="16.9" r="1" fill="currentColor" />
      <path d="M11 7.1h6M11 16.9h6" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
    </svg>
  );
}

type CloudPick = "gemini" | "openai" | "anthropic" | "servidor";

const ANTHROPIC_MODELS = [
  { id: "claude-opus-5-5", label: "Claude Opus 5.5" },
  { id: "claude-sonnet-5-5", label: "Claude Sonnet 5.5" },
  { id: "claude-haiku-5-5", label: "Claude Haiku 5.5" },
  { id: "claude-fable-5-2", label: "Claude Fable 5.2" },
];
const SERVER_KINDS = [
  { id: "openai", label: "Compatible con OpenAI" },
  { id: "ollama", label: "Ollama" },
  { id: "anthropic", label: "Compatible con Anthropic" },
];

function choiceList(value: unknown, fallback: { id: string; label: string }[]) {
  if (!Array.isArray(value)) return fallback;
  const next = value
    .filter((item): item is { id: string; nombre: string } => Boolean(item) && typeof item.id === "string" && typeof item.nombre === "string")
    .map((item) => ({ id: item.id, label: item.nombre }));
  return next.length ? next : fallback;
}

function fill(template: string, vars: Record<string, string>) {
  return template.replace(/\{(\w+)\}/g, (_, key: string) => vars[key] ?? "");
}

const SPECTRUM_BARS = 28;
const EMPTY_SPECTRUM = Array.from({ length: SPECTRUM_BARS }, () => 0);
const OPENAI_CHAT_MODELS = [
  { id: "gpt-5.6-luna", label: "GPT-5.6 Luna" },
  { id: "gpt-6-luna", label: "GPT-6 Luna" },
  { id: "gpt-5.6-sol", label: "GPT-5.6 Sol" },
  { id: "gpt-6.1-terra", label: "GPT-6.1 Terra" },
  { id: "gpt-6.1-sol", label: "GPT-6.1 Sol" },
  { id: "gpt-6-astra", label: "GPT-6 Astra" },
];
const OPENAI_CALL_MODELS = [
  { id: "gpt-realtime-2.1", label: "GPT Realtime 2.1" },
];

function SetupSelect({
  id,
  label,
  value,
  options,
  onChange,
}: {
  id: string;
  label: string;
  value: string;
  options: { id: string; label: string }[];
  onChange: (id: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const [place, setPlace] = useState({ top: 0, left: 0, width: 0, maxHeight: 220 });
  const current = options.find((item) => item.id === value)?.label || options[0]?.label || "";

  function placeMenu() {
    const node = buttonRef.current;
    if (!node) return;
    const rect = node.getBoundingClientRect();
    const below = window.innerHeight - rect.bottom - 12;
    const above = rect.top - 12;
    const openUp = below < 170 && above > below;
    const maxHeight = Math.max(120, Math.min(260, openUp ? above : below));
    setPlace({
      top: openUp ? Math.max(8, rect.top - 6 - maxHeight) : rect.bottom + 6,
      left: rect.left,
      width: rect.width,
      maxHeight,
    });
  }

  useEffect(() => {
    if (!open) return;
    placeMenu();
    const onDoc = (event: MouseEvent) => {
      const target = event.target as Node;
      if (rootRef.current?.contains(target)) return;
      if (document.getElementById(`${id}-menu`)?.contains(target)) return;
      setOpen(false);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };
    window.addEventListener("resize", placeMenu);
    window.addEventListener("scroll", placeMenu, true);
    document.addEventListener("mousedown", onDoc);
    document.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("resize", placeMenu);
      window.removeEventListener("scroll", placeMenu, true);
      document.removeEventListener("mousedown", onDoc);
      document.removeEventListener("keydown", onKey);
    };
  }, [open, id]);

  return (
    <div className="pretty-select setup-select" ref={rootRef}>
      <label htmlFor={id}>{label}</label>
      <button
        id={id}
        ref={buttonRef}
        type="button"
        className={open ? "open" : ""}
        aria-haspopup="listbox"
        aria-expanded={open}
        onClick={() => {
          if (open) {
            setOpen(false);
            return;
          }
          placeMenu();
          setOpen(true);
        }}
      >
        <span>{current}</span>
        <svg viewBox="0 0 16 16" aria-hidden="true">
          <path d="M3.5 6.2 8 10.4l4.5-4.2" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" />
        </svg>
      </button>
      {open
        ? createPortal(
            <ul
              id={`${id}-menu`}
              className="pretty-menu setup-select-menu"
              role="listbox"
              style={{ top: place.top, left: place.left, width: place.width, maxHeight: place.maxHeight }}
            >
              {options.map((item) => (
                <li key={`${id}-${item.id || "default"}`}>
                  <button
                    type="button"
                    role="option"
                    aria-selected={item.id === value}
                    className={item.id === value ? "on" : ""}
                    onClick={() => {
                      onChange(item.id);
                      setOpen(false);
                    }}
                  >
                    {item.label}
                  </button>
                </li>
              ))}
            </ul>,
            document.body,
          )
        : null}
    </div>
  );
}

type LocalRow = {
  id: string;
  nombre: string;
  bytes: number;
  recibidos: number;
  instalado: boolean;
  estado: string;
  porcentaje: number;
  orden: string;
  elegido: boolean;
  detalle: string;
  externo: boolean;
  origen: string;
};

type EarRow = LocalPiece;

function modelSize(bytes: number) {
  if (bytes >= 1_000_000_000) return `${(bytes / 1_000_000_000).toFixed(1)} GB`;
  if (bytes >= 1_000_000) return `${Math.round(bytes / 1_000_000)} MB`;
  return "0 MB";
}

function progressLine(template: string, percent: number, got: number, total: number) {
  return fill(template, {
    percent: String(Math.max(0, Math.min(100, Math.round(percent)))),
    done: modelSize(got),
    total: modelSize(total),
  });
}

function asRows(data: { modelos?: Partial<LocalRow>[] }): LocalRow[] {
  if (!Array.isArray(data.modelos)) return [];
  return data.modelos.map((item) => ({
    id: String(item.id || ""),
    nombre: String(item.nombre || ""),
    bytes: Number(item.bytes || 0),
    recibidos: Number(item.recibidos || 0),
    instalado: Boolean(item.instalado),
    estado: String(item.estado || "idle"),
    porcentaje: Number(item.porcentaje || 0),
    orden: String(item.orden || ""),
    elegido: Boolean(item.elegido),
    detalle: String(item.detalle || ""),
    externo: Boolean(item.externo),
    origen: String(item.origen || ""),
  }));
}

function asEar(data: Partial<EarRow> | Record<string, unknown>): EarRow {
  return asPiece(data as Record<string, unknown>);
}

export function Setup({ onDone }: { onDone: () => void }) {
  const [step, setStep] = useState<Step>("idioma");
  const [lang, setLang] = useState<Lang>("es");
  const [mascot, setMascot] = useState<MascotId>("dino");
  const [gemini, setGemini] = useState("");
  const [openai, setOpenai] = useState("");
  const [openaiModel, setOpenaiModel] = useState("gpt-5.6-luna");
  const [openaiCallModel, setOpenaiCallModel] = useState("gpt-realtime-2.1");
  const [activa, setActiva] = useState<CloudPick>("gemini");
  const [anthropic, setAnthropic] = useState("");
  const [anthropicModel, setAnthropicModel] = useState("claude-opus-5-5");
  const [anthropicModels, setAnthropicModels] = useState(ANTHROPIC_MODELS);
  const [serverUrl, setServerUrl] = useState("");
  const [serverKey, setServerKey] = useState("");
  const [serverKind, setServerKind] = useState("openai");
  const [serverKinds, setServerKinds] = useState(SERVER_KINDS);
  const [serverModel, setServerModel] = useState("");
  const [serverModels, setServerModels] = useState<string[]>([]);
  const [serverName, setServerName] = useState("");
  const [serverBusy, setServerBusy] = useState(false);
  const [serverMsg, setServerMsg] = useState("");
  const [sizeFilter, setSizeFilter] = useState<SizeBucket>("");
  const [picked, setPicked] = useState(false);
  const [route, setRoute] = useState<Route>("");
  const [models, setModels] = useState<LocalRow[]>([]);
  const [voice, setVoice] = useState<EarRow>(emptyPiece());
  const [ear, setEar] = useState<EarRow>(emptyPiece());
  const [reqPassed, setReqPassed] = useState<Record<string, boolean>>({});
  const [reqNote, setReqNote] = useState<Record<string, string>>({});
  const [showKeys, setShowKeys] = useState(false);
  const [keysOk, setKeysOk] = useState(false);
  const [keysMsg, setKeysMsg] = useState("");
  const [keysBusy, setKeysBusy] = useState(false);
  const [devices, setDevices] = useState<{ deviceId: string; label: string }[]>([]);
  const [deviceId, setDeviceId] = useState("");
  const [micState, setMicState] = useState<"idle" | "ok" | "denied" | "empty" | "none">("idle");
  const [micLive, setMicLive] = useState(false);
  const [cameras, setCameras] = useState<{ deviceId: string; label: string }[]>([]);
  const [cameraId, setCameraId] = useState("");
  const [camState, setCamState] = useState<"idle" | "ok" | "denied" | "empty" | "none">("idle");
  const [camLive, setCamLive] = useState(false);
  const [accepted, setAccepted] = useState(false);
  const [regNombre, setRegNombre] = useState("");
  const [regTelefono, setRegTelefono] = useState("");
  const [regCorreo, setRegCorreo] = useState("");
  const [pcId, setPcId] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [version, setVersion] = useState("1.0.2");
  const spectrumRef = useRef<HTMLDivElement>(null);
  const spectrumStreamRef = useRef<MediaStream | null>(null);
  const camPreviewRef = useRef<HTMLVideoElement>(null);
  const camStreamRef = useRef<MediaStream | null>(null);

  const registroEstado = (() => {
    const nombre = regNombre.trim();
    const telefono = regTelefono.replace(/\s+/g, "");
    const correo = regCorreo.trim();
    return {
      nombreOk: nombre.length >= 2,
      telefonoOk: /^\+?[0-9]{7,18}$/.test(telefono),
      correoOk: /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(correo),
    };
  })();
  const registroValido = registroEstado.nombreOk && registroEstado.telefonoOk && registroEstado.correoOk;

  const t = osCopy(COPY[lang]);
  const registroHints = [
    !registroEstado.nombreOk ? t.regNeedName : "",
    !registroEstado.telefonoOk ? t.regNeedPhone : "",
    !registroEstado.correoOk ? t.regNeedEmail : "",
  ].filter(Boolean);
  const steps = useMemo<Step[]>(() => {
    const mid: Step[] = route === "local" ? ["local"] : route === "nube" ? ["proveedor", "claves"] : [];
    return ["idioma", "mascota", "ruta", ...mid, "microfono", "camara", "registro", "terminos", "bienvenida"];
  }, [route]);
  const index = steps.indexOf(step);
  const name = nameOf(mascot);
  const terms = useMemo(() => termsText(lang), [lang]);
  const versionText =
    lang === "en" ? `Version ${version}` : lang === "hi" ? `संस्करण ${version}` : `Versión ${version}`;

  useEffect(() => {
    document.documentElement.dataset.mascota = mascot;
  }, [mascot]);

  useEffect(() => {
    const stopLiveStream = () => {
      spectrumStreamRef.current?.getTracks().forEach((track) => track.stop());
      spectrumStreamRef.current = null;
    };

    const paint = (values: number[]) => {
      const bars = spectrumRef.current?.children;
      if (!bars) return;
      for (let i = 0; i < bars.length; i += 1) {
        const bar = bars[i] as HTMLElement;
        bar.style.transform = `scaleY(${0.08 + (values[i] ?? 0) * 0.92})`;
      }
    };

    if (step !== "microfono" || micState !== "ok") {
      stopLiveStream();
      setMicLive(false);
      paint(EMPTY_SPECTRUM);
      return;
    }

    let alive = true;
    let raf = 0;
    let ctx: AudioContext | null = null;

    const openMic = async (preferred: string) => {
      const base = { echoCancellation: true, noiseSuppression: true };
      if (!preferred) {
        return navigator.mediaDevices.getUserMedia({ audio: base, video: false });
      }
      try {
        return await navigator.mediaDevices.getUserMedia({
          audio: { ...base, deviceId: { exact: preferred } },
          video: false,
        });
      } catch {
        return navigator.mediaDevices.getUserMedia({
          audio: { ...base, deviceId: { ideal: preferred } },
          video: false,
        });
      }
    };

    const start = async () => {
      stopLiveStream();
      setMicLive(false);
      paint(EMPTY_SPECTRUM);
      try {
        const stream = await openMic(deviceId);
        if (!alive) {
          stream.getTracks().forEach((track) => track.stop());
          return;
        }
        spectrumStreamRef.current = stream;
        const listed = await navigator.mediaDevices.enumerateDevices();
        if (!alive) return;
        const inputs = listed.filter((item) => item.kind === "audioinput" && item.deviceId);
        setDevices(inputs.map((item, deviceIndex) => ({
          deviceId: item.deviceId,
          label: item.label || `${t.micPick} ${deviceIndex + 1}`,
        })));
        ctx = new AudioContext();
        await ctx.resume();
        if (!alive) {
          void ctx.close();
          return;
        }
        const source = ctx.createMediaStreamSource(stream);
        const analyser = ctx.createAnalyser();
        analyser.fftSize = 256;
        analyser.smoothingTimeConstant = 0.7;
        source.connect(analyser);
        const data = new Uint8Array(analyser.frequencyBinCount);
        setMicLive(true);

        const tick = () => {
          if (!alive) return;
          analyser.getByteFrequencyData(data);
          const next = new Array<number>(SPECTRUM_BARS);
          const usable = Math.floor(data.length * 0.55);
          for (let band = 0; band < SPECTRUM_BARS; band += 1) {
            const from = Math.floor((band / SPECTRUM_BARS) * usable);
            const to = Math.max(from + 1, Math.floor(((band + 1) / SPECTRUM_BARS) * usable));
            let sum = 0;
            for (let bin = from; bin < to; bin += 1) sum += data[bin] ?? 0;
            const avg = sum / (to - from) / 255;
            next[band] = Math.min(1, Math.pow(avg, 0.82) * 1.4);
          }
          paint(next);
          raf = requestAnimationFrame(tick);
        };
        raf = requestAnimationFrame(tick);
      } catch {
        if (alive) {
          setMicLive(false);
          paint(EMPTY_SPECTRUM);
        }
      }
    };

    void start();
    return () => {
      alive = false;
      cancelAnimationFrame(raf);
      stopLiveStream();
      void ctx?.close();
      setMicLive(false);
      paint(EMPTY_SPECTRUM);
    };
  }, [step, micState, deviceId, t.micPick]);

  useEffect(() => {
    const stopCam = () => {
      camStreamRef.current?.getTracks().forEach((track) => track.stop());
      camStreamRef.current = null;
      if (camPreviewRef.current) camPreviewRef.current.srcObject = null;
    };

    if (step !== "camara" || camState !== "ok") {
      stopCam();
      setCamLive(false);
      return;
    }

    let alive = true;
    const openCam = async (preferred: string) => {
      const video: MediaTrackConstraints = { width: { ideal: 1280 }, height: { ideal: 720 } };
      if (!preferred) return navigator.mediaDevices.getUserMedia({ audio: false, video });
      try {
        return await navigator.mediaDevices.getUserMedia({
          audio: false,
          video: { ...video, deviceId: { exact: preferred } },
        });
      } catch {
        return navigator.mediaDevices.getUserMedia({
          audio: false,
          video: { ...video, deviceId: { ideal: preferred } },
        });
      }
    };

    const start = async () => {
      stopCam();
      setCamLive(false);
      try {
        const stream = await openCam(cameraId);
        if (!alive) {
          stream.getTracks().forEach((track) => track.stop());
          return;
        }
        camStreamRef.current = stream;
        const node = camPreviewRef.current;
        if (node) {
          node.srcObject = stream;
          await node.play().catch(() => undefined);
        }
        const listed = await navigator.mediaDevices.enumerateDevices();
        if (!alive) return;
        const inputs = listed.filter((item) => item.kind === "videoinput" && item.deviceId);
        setCameras(inputs.map((item, deviceIndex) => ({
          deviceId: item.deviceId,
          label: item.label || `${t.camPick} ${deviceIndex + 1}`,
        })));
        setCamLive(true);
        if (!inputs.length) setCamState("empty");
      } catch {
        if (alive) {
          setCamLive(false);
          setCamState("denied");
        }
      }
    };

    void start();
    return () => {
      alive = false;
      stopCam();
      setCamLive(false);
    };
  }, [step, camState, cameraId, t.camPick]);

  useEffect(() => {
    let cancel = false;
    fetch("/api/inicio")
      .then((response) => response.json())
      .then((data: {
        version?: string;
        idioma?: string;
        mascota?: string;
        microfono?: string;
        sinMicrofono?: boolean;
        claves?: boolean;
        pcId?: string;
      }) => {
        if (cancel) return;
        if (data.version) setVersion(data.version);
        setLang(asLang(data.idioma));
        setMascot(asMascot(data.mascota));
        if (typeof data.pcId === "string" && data.pcId.trim()) {
          setPcId(data.pcId.trim());
        }
        if (data.sinMicrofono) {
          setMicState("none");
        } else if (data.microfono) {
          setDeviceId(data.microfono === "default" ? "" : data.microfono);
          setMicState("ok");
        }
        if (data.claves) setKeysOk(true);
      })
      .catch(() => undefined);
    fetch("/api/claves")
      .then((response) => response.json())
      .then((data: {
        gemini?: string;
        openai?: string;
        activa?: string;
        modeloOpenai?: string;
        modeloLlamadaOpenai?: string;
        anthropic?: string;
        modeloAnthropic?: string;
        servidorUrl?: string;
        servidorClave?: string;
        servidorModelo?: string;
        servidorTipo?: string;
        servidorNombre?: string;
        opciones?: { anthropic?: unknown; servidorTipos?: unknown };
      }) => {
        if (cancel) return;
        setGemini(data.gemini || "");
        setOpenai(data.openai || "");
        setAnthropic(data.anthropic || "");
        if (data.modeloAnthropic) setAnthropicModel(data.modeloAnthropic);
        setAnthropicModels((current) => choiceList(data.opciones?.anthropic, current));
        setServerKinds((current) => choiceList(data.opciones?.servidorTipos, current));
        setServerUrl(data.servidorUrl || "");
        setServerKey(data.servidorClave || "");
        setServerModel(data.servidorModelo || "");
        if (data.servidorTipo) setServerKind(data.servidorTipo);
        setServerName(data.servidorNombre || "");
        if (OPENAI_CHAT_MODELS.some((item) => item.id === data.modeloOpenai)) setOpenaiModel(data.modeloOpenai || "gpt-5.6-luna");
        if (OPENAI_CALL_MODELS.some((item) => item.id === data.modeloLlamadaOpenai)) setOpenaiCallModel(data.modeloLlamadaOpenai || "gpt-realtime-2.1");
        if (data.activa === "local") setRoute("local");
        else if (
          data.activa === "openai" || data.activa === "gemini" || data.activa === "anthropic" || data.activa === "servidor"
          || data.gemini || data.openai || data.anthropic || data.servidorUrl
        ) {
          setRoute("nube");
          setActiva(data.activa === "openai" || data.activa === "anthropic" || data.activa === "servidor" ? data.activa : "gemini");
          setPicked(true);
        }
      })
      .catch(() => undefined);
    return () => {
      cancel = true;
    };
  }, []);

  useEffect(() => {
    if (step !== "local") return;
    let cancel = false;
    const pull = () => {
      void fetch("/api/local/modelo")
        .then((response) => response.json())
        .then((data: { modelos?: Partial<LocalRow>[] }) => {
          if (!cancel) setModels(asRows(data));
        })
        .catch(() => undefined);
      void fetch("/api/local/voz")
        .then((response) => response.json())
        .then((data: Partial<EarRow>) => {
          if (!cancel) setVoice(asEar(data));
        })
        .catch(() => undefined);
      void fetch("/api/local/oido")
        .then((response) => response.json())
        .then((data: Partial<EarRow>) => {
          if (!cancel) setEar(asEar(data));
        })
        .catch(() => undefined);
    };
    pull();
    const timer = window.setInterval(pull, 700);
    return () => {
      cancel = true;
      window.clearInterval(timer);
    };
  }, [step]);

  const go = (next: Step) => {
    setError("");
    setStep(next);
  };

  const saveIdentity = async (payload: Record<string, string>) => {
    const response = await fetch("/api/identidad", {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload),
    });
    if (!response.ok) {
      const data = await response.json().catch(() => ({}));
      throw new Error(String(data.detail || t.saveFail));
    }
  };

  const askMic = async () => {
    setError("");
    try {
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true, video: false });
      stream.getTracks().forEach((track) => track.stop());
      const listed = await navigator.mediaDevices.enumerateDevices();
      const inputs = listed.filter((item) => item.kind === "audioinput" && item.deviceId);
      setDevices(inputs.map((item, index) => ({
        deviceId: item.deviceId,
        label: item.label || `${t.micPick} ${index + 1}`,
      })));
      if (!inputs.length) {
        setMicState("empty");
        return;
      }
      setDeviceId((current) => current || inputs[0].deviceId);
      setMicState("ok");
    } catch {
      setMicState("denied");
    }
  };

  const askCam = async () => {
    setError("");
    try {
      const stream = await navigator.mediaDevices.getUserMedia({ audio: false, video: true });
      stream.getTracks().forEach((track) => track.stop());
      const listed = await navigator.mediaDevices.enumerateDevices();
      const inputs = listed.filter((item) => item.kind === "videoinput" && item.deviceId);
      setCameras(inputs.map((item, index) => ({
        deviceId: item.deviceId,
        label: item.label || `${t.camPick} ${index + 1}`,
      })));
      if (!inputs.length) {
        setCamState("empty");
        return;
      }
      setCameraId((current) => current || inputs[0].deviceId);
      setCamState("ok");
    } catch {
      setCamState("denied");
    }
  };

  const continueFrom = async () => {
    setBusy(true);
    setError("");
    try {
      if (step === "idioma") {
        await saveIdentity({ idioma: lang });
        go("mascota");
        return;
      }
      if (step === "mascota") {
        await saveIdentity({ mascota: mascot });
        go("ruta");
        return;
      }
      if (step === "ruta") {
        go(route === "local" ? "local" : "proveedor");
        return;
      }
      if (step === "proveedor") {
        go("claves");
        return;
      }
      if (step === "claves") {
        setKeysBusy(true);
        const response = await fetch("/api/claves/probar", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({
            gemini,
            openai,
            anthropic: activa === "anthropic" ? anthropic : "",
            activa,
            modeloOpenai: activa === "openai" ? openaiModel : "",
            modeloLlamadaOpenai: activa === "openai" ? openaiCallModel : "",
            modeloAnthropic: activa === "anthropic" ? anthropicModel : "",
            ...(activa === "servidor"
              ? {
                  servidorUrl: serverUrl.trim(),
                  servidorClave: serverKey.trim(),
                  servidorTipo: serverKind,
                  servidorModelo: serverModel.trim(),
                  servidorNombre: serverName.trim(),
                }
              : {}),
          }),
        });
        const data = await response.json().catch(() => ({}));
        if (!response.ok) throw new Error(String(data.detail || t.checkFail));
        if (activa === "servidor" && Array.isArray(data.modelos)) {
          setServerModels(data.modelos.filter((item: unknown): item is string => typeof item === "string"));
          if (typeof data.servidorModelo === "string") setServerModel(data.servidorModelo);
        }
        setKeysOk(true);
        setKeysMsg(t.keysOk);
        go("microfono");
        return;
      }
      if (step === "local") {
        const response = await fetch("/api/local/activar", { method: "POST" });
        const data = await response.json().catch(() => ({}));
        if (!response.ok) {
          const code = String(data.detail || "");
          throw new Error(code === "falta-voz" || code === "sin-elegido" || code === "falta-modelo" || code === "modelo-descargando" ? t.localNeed : t.localFail);
        }
        go("microfono");
        return;
      }
      if (step === "microfono") {
        if (micState === "ok") {
          const label = devices.find((item) => item.deviceId === deviceId)?.label || t.micDefault;
          await saveIdentity({
            sinMicrofono: "no",
            microfono: deviceId || "default",
            microfonoNombre: label,
            mudo: "no",
          });
        } else if (micState === "none" || micState === "empty" || micState === "denied") {
          await saveIdentity({ sinMicrofono: "si", mudo: "si", microfono: "", microfonoNombre: "" });
        } else {
          throw new Error(lang === "en" ? "Allow the microphone or continue without one." : lang === "hi" ? "माइक की अनुमति दें या बिना माइक आगे बढ़ें।" : "Permite el micrófono o continúa sin uno.");
        }
        go("camara");
        return;
      }
      if (step === "camara") {
        if (camState === "ok") {
          const label = cameras.find((item) => item.deviceId === cameraId)?.label || t.camDefault;
          await saveIdentity({
            sinCamara: "no",
            camara: cameraId || "default",
            camaraNombre: label,
          });
        } else if (camState === "none" || camState === "empty" || camState === "denied") {
          await saveIdentity({ sinCamara: "si", camara: "", camaraNombre: "" });
        } else {
          throw new Error(lang === "en" ? "Allow the camera or continue without one." : lang === "hi" ? "कैमरा की अनुमति दें या बिना कैमरा आगे बढ़ें।" : "Permite la cámara o continúa sin una.");
        }
        go("registro");
        return;
      }
      if (step === "registro") {
        if (!registroValido) throw new Error(t.regInvalid);
        if (typeof navigator !== "undefined" && navigator.onLine === false) {
          throw new Error(t.regOffline);
        }
        let resolvedPcId = pcId.trim();
        if (!resolvedPcId) {
          try {
            const inicio = await fetch("/api/inicio").then((r) => r.json());
            if (typeof inicio?.pcId === "string") resolvedPcId = inicio.pcId.trim();
          } catch {
            resolvedPcId = "";
          }
          if (resolvedPcId) setPcId(resolvedPcId);
        }
        if (!resolvedPcId) throw new Error(t.regNoPc);
        const payload = {
          nombre: regNombre.trim(),
          telefono: regTelefono.replace(/\s+/g, ""),
          correo: regCorreo.trim().toLowerCase(),
          pcId: resolvedPcId,
          version: version.trim() || undefined,
          origen: "git",
        };
        let response: Response;
        try {
          response = await fetch(REGISTRO_URL, {
            method: "POST",
            headers: {
              "Content-Type": "application/json",
              Accept: "application/json",
            },
            body: JSON.stringify(payload),
          });
        } catch (exc) {
          const detail = exc instanceof Error ? exc.message.toLowerCase() : "";
          if (typeof navigator !== "undefined" && navigator.onLine === false) {
            throw new Error(t.regOffline);
          }
          if (detail.includes("timeout") || detail.includes("timed out") || detail.includes("aborted")) {
            throw new Error(t.regTimeout);
          }
          if (
            detail.includes("failed to fetch") ||
            detail.includes("networkerror") ||
            detail.includes("network request failed") ||
            detail.includes("load failed")
          ) {
            throw new Error(t.regNoNet);
          }
          if (detail.includes("blocked") || detail.includes("cors") || detail.includes("ssl") || detail.includes("cert")) {
            throw new Error(t.regBlocked);
          }
          throw new Error(t.regFail);
        }
        const data = await response.json().catch(() => ({} as { ok?: boolean; error?: string; id?: string }));
        if (!response.ok || data.ok === false) {
          const serverError = typeof data.error === "string" ? data.error.trim() : "";
          if (serverError) throw new Error(serverError);
          if (response.status >= 500 || response.status === 0) {
            throw new Error(fill(t.regServer, { code: String(response.status || "sin respuesta") }));
          }
          if (response.status === 408 || response.status === 504) {
            throw new Error(t.regTimeout);
          }
          throw new Error(fill(t.regServer, { code: String(response.status) }));
        }
        try {
          await saveIdentity({
            registroNombre: payload.nombre,
            registroTelefono: payload.telefono,
            registroCorreo: payload.correo,
            registroId: String(data.id || ""),
            registroPcId: resolvedPcId,
            pcId: resolvedPcId,
          });
        } catch {
          throw new Error(t.regSaveLocal);
        }
        go("terminos");
        return;
      }
      if (step === "terminos") {
        if (!accepted) throw new Error(t.termsAccept);
        await saveIdentity({ terminos: "si" });
        go("bienvenida");
        return;
      }
      if (step === "bienvenida") {
        const response = await fetch("/api/inicio/terminar", { method: "POST" });
        const data = await response.json().catch(() => ({}));
        if (!response.ok) throw new Error(String(data.detail || t.finishFail));
        onDone();
      }
    } catch (exc) {
      setError(exc instanceof Error ? exc.message : String(exc));
    } finally {
      setKeysBusy(false);
      setBusy(false);
    }
  };

  const localReady = models.some((row) => row.instalado && row.elegido) && voice.instalado && ear.instalado
    && !models.some((row) => row.estado === "descargando")
    && ear.estado !== "descargando";

  const postModel = async (path: string, id: string) => {
    const response = await fetch(path, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ id }),
    });
    const data = await response.json().catch(() => ({}));
    if (!response.ok) throw new Error(String((data as { detail?: string }).detail || t.localFail));
    const rows = asRows(data as { modelos?: Partial<LocalRow>[] });
    if (rows.length) setModels(rows);
  };

  const pieceAction = async (kind: "voz" | "oido", action: CatalogAction, id: string) => {
    setError("");
    try {
      const response = await fetch(`/api/local/${kind}/${action}`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ id }),
      });
      const data = await response.json().catch(() => ({}));
      if (!response.ok) throw new Error(String((data as { detail?: string }).detail || t.localFail));
      if (kind === "voz") setVoice(asEar(data));
      else setEar(asEar(data));
    } catch (exc) {
      setError(exc instanceof Error && exc.message !== "no-requisitos" ? exc.message : t.localFail);
    }
  };

  const checkModel = async (id: string, nombre: string) => {
    setError("");
    const response = await fetch("/api/local/requisitos", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ id }),
    });
    const data = await response.json().catch(() => ({})) as { puede?: boolean; ramOk?: boolean; discoOk?: boolean };
    if (!response.ok) {
      setReqNote((prev) => ({ ...prev, [id]: t.localFail }));
      return;
    }
    setReqPassed((prev) => ({ ...prev, [id]: Boolean(data.puede) }));
    const note = data.puede
      ? fill(t.localYes, { name: nombre })
      : !data.ramOk
        ? fill(t.localNoRam, { name: nombre })
        : fill(t.localNoDisk, { name: nombre });
    setReqNote((prev) => ({ ...prev, [id]: note }));
  };

  const canNext =
    step === "idioma" ||
    step === "mascota" ||
    (step === "ruta" && (route === "nube" || route === "local")) ||
    (step === "proveedor" && picked) ||
    (step === "claves" && Boolean((activa === "openai" ? openai : activa === "anthropic" ? anthropic : activa === "servidor" ? serverUrl : gemini).trim())) ||
    (step === "local" && localReady) ||
    (step === "microfono" && (micState === "ok" || micState === "none" || micState === "empty" || micState === "denied")) ||
    (step === "camara" && (camState === "ok" || camState === "none" || camState === "empty" || camState === "denied")) ||
    (step === "registro" && registroValido) ||
    (step === "terminos" && accepted) ||
    step === "bienvenida";

  return (
    <div className="setup" data-step={step}>
      <div className="setup-aura" aria-hidden="true" />
      <div className="setup-grain" aria-hidden="true" />
      <div className="setup-shell">
        <header className="setup-top">
          <div>
            <p className="setup-brand">{name}</p>
            <p className="setup-progress">{fill(t.progress, { n: String(index + 1), total: String(steps.length) })}</p>
            <p className="setup-version">{versionText}</p>
          </div>
          <div className="setup-dots" aria-hidden="true">
            {steps.map((item) => (
              <i key={item} data-on={item === step ? "1" : steps.indexOf(item) < index ? "done" : "0"} />
            ))}
          </div>
        </header>

        <AnimatePresence mode="wait">
          <motion.div
            key={step}
            className={`setup-card${step === "terminos" ? " terms" : ""}`}
            initial={{ opacity: 0, y: 18 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -12 }}
            transition={{ duration: 0.35, ease: [0.22, 1, 0.36, 1] }}
          >
            {step === "idioma" ? (
              <>
                <h1>{t.langTitle}</h1>
                <p className="setup-note">{t.langNote}</p>
                <div className="setup-choices">
                  {([
                    ["es", "Español", "Spanish", "ES"],
                    ["en", "English", "Inglés", "EN"],
                    ["hi", "हिन्दी", "Hindi", "HI"],
                  ] as const).map(([id, label, sub, code]) => (
                    <button
                      key={id}
                      type="button"
                      className={`setup-choice lang${lang === id ? " on" : ""}`}
                      onClick={() => setLang(id)}
                    >
                      <span className="setup-lang-code">{code}</span>
                      <span className="setup-lang-text">
                        <strong>{label}</strong>
                        <em>{sub}</em>
                      </span>
                      <RadioMark />
                    </button>
                  ))}
                </div>
              </>
            ) : null}

            {step === "mascota" ? (
              <>
                <h1>{t.mascotTitle}</h1>
                <p className="setup-note">{t.mascotNote}</p>
                <div className="setup-mascots">
                  {MASCOTS.map((item) => (
                    <button
                      key={item.id}
                      type="button"
                      className={`setup-mascot${mascot === item.id ? " on" : ""}`}
                      data-mascota={item.id}
                      onClick={() => setMascot(item.id)}
                    >
                      <span className="setup-face">
                        <Mascot pose="idle" kind={item.id} />
                      </span>
                      <strong>{item.name}</strong>
                      <em>{mascotTagline(lang, item.id)}</em>
                    </button>
                  ))}
                </div>
              </>
            ) : null}

            {step === "ruta" ? (
              <>
                <h1>{t.routeTitle}</h1>
                <p className="setup-note">{t.routeNote}</p>
                <div className="setup-paths">
                  <button
                    type="button"
                    className={`setup-path cloud${route === "nube" ? " on" : ""}`}
                    onClick={() => setRoute("nube")}
                  >
                    <span className="setup-reco">
                      <svg viewBox="0 0 16 16" aria-hidden="true">
                        <path fill="currentColor" d="M8 1.2 9.6 6.4 14.8 8 9.6 9.6 8 14.8 6.4 9.6 1.2 8 6.4 6.4z" />
                      </svg>
                      {t.routeReco}
                    </span>
                    <span className="setup-path-head">
                      <span className="setup-path-icon cloud"><CloudIcon /></span>
                      <span>
                        <span className="setup-path-kicker">{t.routeCloud}</span>
                        <strong>{t.routeCloudTitle}</strong>
                      </span>
                    </span>
                    <p>{t.routeCloudNote}</p>
                    <ul className="setup-path-list">
                      {t.cloudPros.map((item, i) => (
                        <li key={item} className={i === t.cloudPros.length - 1 ? "con" : ""}>{item}</li>
                      ))}
                    </ul>
                    <span className="setup-path-foot">
                      <span className="setup-pills">
                        <i>Gemini</i>
                        <i>ChatGPT</i>
                        <i>Claude</i>
                      </span>
                      <span className="setup-path-pick">{route === "nube" ? t.routePicked : t.routePick}<RadioMark /></span>
                    </span>
                  </button>
                  <button
                    type="button"
                    className={`setup-path local${route === "local" ? " on" : ""}`}
                    onClick={() => setRoute("local")}
                  >
                    <span className="setup-path-head">
                      <span className="setup-path-icon local"><PcIcon /></span>
                      <span>
                        <span className="setup-path-kicker">{t.routeLocal}</span>
                        <strong>{t.routeLocalTitle}</strong>
                      </span>
                    </span>
                    <p>{t.routeLocalNote}</p>
                    <ul className="setup-path-list">
                      {t.localPros.map((item, i) => (
                        <li key={item} className={i === t.localPros.length - 1 ? "con" : ""}>{item}</li>
                      ))}
                    </ul>
                    <span className="setup-path-foot">
                      <span className="setup-pills">
                        <i>Qwen3.5</i>
                      </span>
                      <span className="setup-path-pick">{route === "local" ? t.routePicked : t.routePick}<RadioMark /></span>
                    </span>
                  </button>
                </div>
              </>
            ) : null}

            {step === "proveedor" ? (
              <>
                <h1>{t.providerTitle}</h1>
                <p className="setup-note">{t.providerNote}</p>
                <div className="setup-brand-picks">
                  <button
                    type="button"
                    className={`setup-brand-pick gemini${picked && activa === "gemini" ? " on" : ""}`}
                    onClick={() => {
                      setActiva("gemini");
                      setPicked(true);
                      setKeysOk(false);
                    }}
                  >
                    <GeminiLogo />
                    <span>
                      <strong>{t.gemini}</strong>
                      <p>Google</p>
                    </span>
                  </button>
                  <button
                    type="button"
                    className={`setup-brand-pick chatgpt${picked && activa === "openai" ? " on" : ""}`}
                    onClick={() => {
                      setActiva("openai");
                      setPicked(true);
                      setKeysOk(false);
                    }}
                  >
                    <ChatGptLogo />
                    <span>
                      <strong>{t.openai}</strong>
                      <p>OpenAI</p>
                    </span>
                  </button>
                  <button
                    type="button"
                    className={`setup-brand-pick claude${picked && activa === "anthropic" ? " on" : ""}`}
                    onClick={() => {
                      setActiva("anthropic");
                      setPicked(true);
                      setKeysOk(false);
                    }}
                  >
                    <ClaudeLogo />
                    <span>
                      <strong>{t.anthropic}</strong>
                      <p>Anthropic</p>
                    </span>
                  </button>
                  <button
                    type="button"
                    className={`setup-brand-pick server${picked && activa === "servidor" ? " on" : ""}`}
                    onClick={() => {
                      setActiva("servidor");
                      setPicked(true);
                      setKeysOk(false);
                    }}
                  >
                    <ServerLogo />
                    <span>
                      <strong>{t.server}</strong>
                      <p>{t.serverSub}</p>
                    </span>
                  </button>
                </div>
              </>
            ) : null}

            {step === "claves" ? (
              <>
                <h1>{t.keysTitle}</h1>
                <p className="setup-note">{t.keysNote}</p>
                <div className={`setup-chosen ${activa === "openai" ? "chatgpt" : activa === "anthropic" ? "claude" : activa === "servidor" ? "server" : "gemini"}`}>
                  {activa === "openai" ? <ChatGptLogo /> : activa === "anthropic" ? <ClaudeLogo /> : activa === "servidor" ? <ServerLogo /> : <GeminiLogo />}
                  <strong>{activa === "openai" ? t.openai : activa === "anthropic" ? t.anthropic : activa === "servidor" ? t.server : t.gemini}</strong>
                </div>
                {activa === "servidor" ? (
                  <div className="setup-keys">
                    <ServerFinder
                      lang={lang}
                      variant="setup"
                      currentUrl={serverUrl}
                      onUse={(found) => {
                        setServerUrl(found.url);
                        setServerKind(found.tipo);
                        setServerModels(found.modelos);
                        if (found.modelos.length && !found.modelos.includes(serverModel)) setServerModel(found.modelos[0]);
                        if (!serverName.trim()) setServerName(found.nombre);
                        setServerMsg("");
                        setError("");
                      }}
                    />
                    <label>
                      <span>{t.serverUrl}</span>
                      <input
                        type="text"
                        value={serverUrl}
                        placeholder="http://192.168.1.10:11434"
                        autoComplete="off"
                        spellCheck={false}
                        onChange={(event) => {
                          setServerUrl(event.target.value);
                          setServerModels([]);
                          setKeysOk(false);
                        }}
                      />
                    </label>
                    <SetupSelect
                      id="setup-server-kind"
                      label={t.serverKind}
                      value={serverKind}
                      options={serverKinds}
                      onChange={(next) => {
                        setServerKind(next);
                        setServerModels([]);
                        setKeysOk(false);
                      }}
                    />
                    <label>
                      <span>{t.serverKey}</span>
                      <input
                        type={showKeys ? "text" : "password"}
                        value={serverKey}
                        autoComplete="off"
                        onChange={(event) => {
                          setServerKey(event.target.value);
                          setKeysOk(false);
                        }}
                      />
                    </label>
                    <button type="button" className="setup-link" onClick={() => setShowKeys((value) => !value)}>
                      {showKeys ? t.hide : t.show}
                    </button>
                    {serverModels.length ? (
                      <SetupSelect
                        id="setup-server-model"
                        label={t.serverModel}
                        value={serverModel}
                        options={(serverModels.includes(serverModel) || !serverModel ? serverModels : [serverModel, ...serverModels]).map((item) => ({ id: item, label: item }))}
                        onChange={setServerModel}
                      />
                    ) : (
                      <label>
                        <span>{t.serverModel}</span>
                        <input
                          type="text"
                          value={serverModel}
                          placeholder={t.serverModelHint}
                          autoComplete="off"
                          spellCheck={false}
                          onChange={(event) => setServerModel(event.target.value)}
                        />
                      </label>
                    )}
                    <button
                      type="button"
                      className="setup-mini"
                      disabled={serverBusy}
                      onClick={() => {
                        if (!serverUrl.trim()) {
                          setError(t.serverNeed);
                          return;
                        }
                        setServerBusy(true);
                        setServerMsg("");
                        setError("");
                        void fetch("/api/servidor/modelos", {
                          method: "POST",
                          headers: { "Content-Type": "application/json" },
                          body: JSON.stringify({ servidorUrl: serverUrl.trim(), servidorClave: serverKey.trim(), servidorTipo: serverKind }),
                        })
                          .then(async (response) => {
                            const data = (await response.json().catch(() => ({}))) as { detail?: string; modelos?: unknown };
                            if (!response.ok) throw new Error(String(data.detail || t.checkFail));
                            const list = Array.isArray(data.modelos) ? data.modelos.filter((item): item is string => typeof item === "string" && Boolean(item)) : [];
                            setServerModels(list);
                            setServerMsg(fill(t.serverFound, { n: String(list.length) }));
                            if (list.length && !list.includes(serverModel)) setServerModel(list[0]);
                          })
                          .catch((exc) => setError(exc instanceof Error ? exc.message : t.checkFail))
                          .finally(() => setServerBusy(false));
                      }}
                    >
                      {serverBusy ? t.serverDetecting : t.serverDetect}
                    </button>
                    {serverMsg ? <p className="setup-ok">{serverMsg}</p> : null}
                    <label>
                      <span>{t.serverName}</span>
                      <input
                        type="text"
                        value={serverName}
                        maxLength={60}
                        autoComplete="off"
                        onChange={(event) => setServerName(event.target.value)}
                      />
                    </label>
                    {keysOk ? <p className="setup-ok">{keysMsg || t.keysOk}</p> : null}
                  </div>
                ) : (
                <div className="setup-keys">
                  <label>
                    <span>{activa === "openai" ? t.keyOpenai : activa === "anthropic" ? t.keyAnthropic : t.keyGemini}</span>
                    <input
                      type={showKeys ? "text" : "password"}
                      value={activa === "openai" ? openai : activa === "anthropic" ? anthropic : gemini}
                      autoComplete="off"
                      onChange={(event) => {
                        if (activa === "openai") setOpenai(event.target.value);
                        else if (activa === "anthropic") setAnthropic(event.target.value);
                        else setGemini(event.target.value);
                        setKeysOk(false);
                      }}
                    />
                  </label>
                  <button type="button" className="setup-link" onClick={() => setShowKeys((value) => !value)}>
                    {showKeys ? t.hide : t.show}
                  </button>
                  {keysOk ? <p className="setup-ok">{keysMsg || t.keysOk}</p> : null}
                  {activa === "anthropic" ? (
                    <SetupSelect
                      id="setup-anthropic-model"
                      label={t.chatModel}
                      value={anthropicModel}
                      options={anthropicModels}
                      onChange={setAnthropicModel}
                    />
                  ) : null}
                  {activa === "openai" ? (
                    <>
                      <SetupSelect
                        id="setup-openai-model"
                        label={t.chatModel}
                        value={openaiModel}
                        options={OPENAI_CHAT_MODELS}
                        onChange={setOpenaiModel}
                      />
                      <SetupSelect
                        id="setup-openai-call"
                        label={t.callModel}
                        value={openaiCallModel}
                        options={OPENAI_CALL_MODELS}
                        onChange={setOpenaiCallModel}
                      />
                    </>
                  ) : null}
                </div>
                )}
              </>
            ) : null}

            {step === "local" ? (
              <>
                <h1>{t.localTitle}</h1>
                <p className="setup-note">{t.localNote}</p>
                <div className="setup-models">
                  <p className="setup-model-label">{t.localText}</p>
                  {models.length > 6 ? (
                    <SetupSelect
                      id="setup-local-size"
                      label={t.catSize}
                      value={sizeFilter}
                      options={sizeOptions(lang)}
                      onChange={(next) => setSizeFilter(next as SizeBucket)}
                    />
                  ) : null}
                  <div className="model-scroll setup-models">
                  {models
                    .filter((row) => !sizeFilter || models.length <= 6 || row.elegido || row.estado === "descargando" || sizeBucket(row.bytes) === sizeFilter)
                    .map((row) => (
                    <article key={row.id} className={`setup-model${row.elegido ? " on" : ""}`}>
                      <div className="setup-model-head">
                        <strong>{row.nombre}</strong>
                        <span>{modelSize(row.bytes)}</span>
                      </div>
                      {row.externo ? <p className="setup-note tight">{fill(t.localFromPc, { app: row.origen || "PC" })}</p> : null}
                      <div className="setup-model-actions">
                        {row.estado === "descargando" ? (
                          <>
                            <button type="button" className="setup-mini" disabled={row.orden === "pausar"} onClick={() => void postModel("/api/local/pausar", row.id).catch((exc: Error) => setError(exc.message || t.localFail))}>{t.localPause}</button>
                            <button type="button" className="setup-mini danger" disabled={row.orden === "cancelar"} onClick={() => void postModel("/api/local/cancelar", row.id).catch((exc) => setError(String(exc.message || t.localFail)))}>{t.localCancel}</button>
                          </>
                        ) : row.estado === "pausado" ? (
                          <>
                            <button type="button" className="setup-mini primary" onClick={() => void postModel("/api/local/descargar", row.id).catch((exc) => setError(String(exc.message || t.localFail)))}>{t.localResume}</button>
                            <button type="button" className="setup-mini danger" onClick={() => void postModel("/api/local/cancelar", row.id).catch((exc) => setError(String(exc.message || t.localFail)))}>{t.localCancel}</button>
                          </>
                        ) : row.instalado ? (
                          <>
                            <button
                              type="button"
                              className={`setup-mini${row.elegido ? " primary" : ""}`}
                              onClick={() => {
                                if (!row.elegido) void postModel("/api/local/elegir", row.id).catch((exc) => setError(String(exc.message || t.localFail)));
                              }}
                            >
                              {row.elegido ? t.localReady : t.localUse}
                            </button>
                            {row.externo ? null : <button type="button" className="setup-mini danger" onClick={() => void postModel("/api/local/borrar", row.id).catch((exc) => setError(String(exc.message || t.localFail)))}>{t.localDelete}</button>}
                          </>
                        ) : (
                          <>
                            <button type="button" className="setup-mini" onClick={() => void checkModel(row.id, row.nombre)}>{t.localCheck}</button>
                            {reqPassed[row.id] ? (
                              <button type="button" className="setup-mini primary" onClick={() => void postModel("/api/local/descargar", row.id).catch((exc) => setError(String(exc.message || t.localFail)))}>{t.localDownload}</button>
                            ) : null}
                          </>
                        )}
                      </div>
                      {row.estado === "descargando" || row.estado === "pausado" ? (
                        <>
                          <p className="model-progress-label">
                            {progressLine(t.localProgress, row.porcentaje, row.recibidos, row.bytes)}
                          </p>
                          <div className="model-progress" role="progressbar" aria-valuenow={row.porcentaje} aria-valuemin={0} aria-valuemax={100}>
                            <span style={{ width: `${row.porcentaje}%` }} />
                          </div>
                        </>
                      ) : null}
                      {reqNote[row.id] ? <p className={`setup-note tight${reqPassed[row.id] ? " ok" : ""}`}>{reqNote[row.id]}</p> : null}
                      {row.detalle === "fail" ? <p className="setup-warn">{t.localFail}</p> : null}
                    </article>
                  ))}
                  </div>
                  <p className="setup-model-label">{t.localVoice}</p>
                  {voice.catalogo.length ? (
                    <LocalCatalog
                      kind="voz"
                      variant="setup"
                      lang={lang}
                      piece={voice}
                      name={name}
                      act={(action, id) => pieceAction("voz", action, id)}
                      select={(props) => <SetupSelect {...props} />}
                    />
                  ) : (
                  <article className={`setup-model${voice.instalado ? " on" : ""}`}>
                    <div className="setup-model-head">
                      <strong>Supertonic 3</strong>
                      <span>{modelSize(voice.bytes)}</span>
                    </div>
                    <div className="setup-model-actions">
                      {voice.estado === "descargando" ? (
                        <button type="button" className="setup-mini danger" disabled={voice.orden === "cancelar"} onClick={() => void fetch("/api/local/voz/cancelar", { method: "POST" }).then((r) => r.json()).then((data) => setVoice(asEar(data))).catch(() => setError(t.localFail))}>{t.localCancel}</button>
                      ) : voice.instalado ? (
                        <>
                          <span className="setup-ready-pill">{t.localReady}</span>
                          <button type="button" className="setup-mini danger" onClick={() => void fetch("/api/local/voz/borrar", { method: "POST" }).then((r) => r.json()).then((data) => setVoice(asEar(data))).catch(() => setError(t.localFail))}>{t.localDelete}</button>
                        </>
                      ) : (
                        <button type="button" className="setup-mini primary" onClick={() => void fetch("/api/local/voz/descargar", { method: "POST" }).then(async (r) => {
                          const data = await r.json().catch(() => ({}));
                          if (!r.ok) throw new Error(String((data as { detail?: string }).detail || t.localFail));
                          setVoice(asEar(data));
                        }).catch((exc) => setError(exc instanceof Error ? exc.message : t.localFail))}>{t.localDownload}</button>
                      )}
                    </div>
                    {voice.estado === "descargando" ? (
                      <>
                        <p className="model-progress-label">
                          {progressLine(t.localProgress, voice.porcentaje, voice.recibidos, voice.bytes)}
                        </p>
                        <div className="model-progress" role="progressbar" aria-valuenow={voice.porcentaje} aria-valuemin={0} aria-valuemax={100}>
                          <span style={{ width: `${voice.porcentaje}%` }} />
                        </div>
                      </>
                    ) : null}
                  </article>
                  )}
                  <p className="setup-model-label">{t.localEar}</p>
                  {ear.catalogo.length ? (
                    <LocalCatalog
                      kind="oido"
                      variant="setup"
                      lang={lang}
                      piece={ear}
                      name={name}
                      act={(action, id) => pieceAction("oido", action, id)}
                      select={(props) => <SetupSelect {...props} />}
                    />
                  ) : (
                  <article className={`setup-model${ear.instalado ? " on" : ""}`}>
                    <div className="setup-model-head">
                      <strong>Qwen3 ASR</strong>
                      <span>{modelSize(ear.bytes)}</span>
                    </div>
                    <div className="setup-model-actions">
                      {ear.estado === "descargando" ? (
                        <button type="button" className="setup-mini danger" disabled={ear.orden === "cancelar"} onClick={() => void fetch("/api/local/oido/cancelar", { method: "POST" }).then((r) => r.json()).then((data) => setEar(asEar(data))).catch(() => setError(t.localFail))}>{t.localCancel}</button>
                      ) : ear.instalado ? (
                        <>
                          <span className="setup-ready-pill">{t.localReady}</span>
                          <button type="button" className="setup-mini danger" onClick={() => void fetch("/api/local/oido/borrar", { method: "POST" }).then((r) => r.json()).then((data) => setEar(asEar(data))).catch(() => setError(t.localFail))}>{t.localDelete}</button>
                        </>
                      ) : (
                        <button type="button" className="setup-mini primary" onClick={() => void fetch("/api/local/oido/descargar", { method: "POST" }).then(async (r) => {
                          const data = await r.json().catch(() => ({}));
                          if (!r.ok) throw new Error(String((data as { detail?: string }).detail || t.localFail));
                          setEar(asEar(data));
                        }).catch((exc) => setError(exc instanceof Error ? exc.message : t.localFail))}>{t.localDownload}</button>
                      )}
                    </div>
                    {ear.estado === "descargando" ? (
                      <>
                        <p className="model-progress-label">
                          {progressLine(t.localProgress, ear.porcentaje, ear.recibidos, ear.bytes)}
                        </p>
                        <div className="model-progress" role="progressbar" aria-valuenow={ear.porcentaje} aria-valuemin={0} aria-valuemax={100}>
                          <span style={{ width: `${ear.porcentaje}%` }} />
                        </div>
                      </>
                    ) : null}
                  </article>
                  )}
                  <p className="setup-note tight">{t.localNeed}</p>
                </div>
              </>
            ) : null}

            {step === "microfono" ? (
              <>
                <h1>{t.micTitle}</h1>
                <p className="setup-note">{t.micNote}</p>
                <div className="setup-mic">
                  {micState !== "none" && devices.length === 0 ? (
                    <button type="button" className="setup-primary ghost" onClick={() => void askMic()}>
                      {t.micAsk}
                    </button>
                  ) : null}
                  {micState !== "none" && devices.length > 0 ? (
                    <SetupSelect
                      id="setup-mic"
                      label={t.micPick}
                      value={deviceId}
                      options={[
                        { id: "", label: t.micDefault },
                        ...devices.map((item) => ({ id: item.deviceId, label: item.label })),
                      ]}
                      onChange={(id) => {
                        setDeviceId(id);
                        setMicState("ok");
                      }}
                    />
                  ) : null}
                  {micState === "ok" ? (
                    <div className="setup-spectrum" aria-live="polite">
                      <div
                        key={deviceId || "default"}
                        className="setup-spectrum-bars"
                        ref={spectrumRef}
                        aria-hidden="true"
                      >
                        {EMPTY_SPECTRUM.map((_, bar) => (
                          <i key={bar} style={{ transform: "scaleY(0.08)" }} />
                        ))}
                      </div>
                      <p>{micLive ? t.micListen : t.micWarm}</p>
                    </div>
                  ) : null}
                  {micState === "none" ? (
                    <button
                      type="button"
                      className="setup-primary ghost"
                      onClick={() => {
                        if (devices.length) {
                          setMicState("ok");
                          return;
                        }
                        void askMic();
                      }}
                    >
                      {t.micUse}
                    </button>
                  ) : null}
                  {micState === "denied" ? <p className="setup-warn">{t.micDenied}</p> : null}
                  {micState === "empty" ? <p className="setup-warn">{t.micEmpty}</p> : null}
                  <button
                    type="button"
                    className={`setup-choice wide${micState === "none" ? " on" : ""}`}
                    onClick={() => {
                      if (micState === "none") {
                        setMicState(devices.length ? "ok" : "idle");
                        return;
                      }
                      setMicState("none");
                    }}
                  >
                    {t.micNone}
                  </button>
                </div>
              </>
            ) : null}

            {step === "camara" ? (
              <>
                <h1>{t.camTitle}</h1>
                <p className="setup-note">{t.camNote}</p>
                <div className="setup-mic">
                  {camState !== "none" && cameras.length === 0 ? (
                    <button type="button" className="setup-primary ghost" onClick={() => void askCam()}>
                      {t.camAsk}
                    </button>
                  ) : null}
                  {camState !== "none" && cameras.length > 0 ? (
                    <SetupSelect
                      id="setup-cam"
                      label={t.camPick}
                      value={cameraId}
                      options={[
                        { id: "", label: t.camDefault },
                        ...cameras.map((item) => ({ id: item.deviceId, label: item.label })),
                      ]}
                      onChange={(id) => {
                        setCameraId(id);
                        setCamState("ok");
                      }}
                    />
                  ) : null}
                  {camState === "ok" ? (
                    <div className="setup-cam">
                      <video ref={camPreviewRef} muted playsInline autoPlay />
                      <p>{camLive ? t.camLook : t.camWarm}</p>
                    </div>
                  ) : null}
                  {camState === "none" ? (
                    <button
                      type="button"
                      className="setup-primary ghost"
                      onClick={() => {
                        if (cameras.length) {
                          setCamState("ok");
                          return;
                        }
                        void askCam();
                      }}
                    >
                      {t.camUse}
                    </button>
                  ) : null}
                  {camState === "denied" ? <p className="setup-warn">{t.camDenied}</p> : null}
                  {camState === "empty" ? <p className="setup-warn">{t.camEmpty}</p> : null}
                  <button
                    type="button"
                    className={`setup-choice wide${camState === "none" ? " on" : ""}`}
                    onClick={() => {
                      if (camState === "none") {
                        setCamState(cameras.length ? "ok" : "idle");
                        return;
                      }
                      setCamState("none");
                    }}
                  >
                    {t.camNone}
                  </button>
                </div>
              </>
            ) : null}

            {step === "registro" ? (
              <>
                <h1>{t.regTitle}</h1>
                <p className="setup-note">{t.regNote}</p>
                <div className="setup-keys">
                  <label>
                    <span>{t.regName}</span>
                    <input
                      type="text"
                      autoComplete="name"
                      value={regNombre}
                      onChange={(event) => setRegNombre(event.target.value)}
                      maxLength={120}
                    />
                  </label>
                  <label>
                    <span>{t.regPhone}</span>
                    <input
                      type="tel"
                      autoComplete="tel"
                      value={regTelefono}
                      onChange={(event) => setRegTelefono(event.target.value)}
                      maxLength={20}
                    />
                  </label>
                  <label>
                    <span>{t.regEmail}</span>
                    <input
                      type="email"
                      autoComplete="email"
                      value={regCorreo}
                      onChange={(event) => setRegCorreo(event.target.value)}
                      maxLength={180}
                    />
                  </label>
                </div>
                {!registroValido ? (
                  <div className="setup-hint" role="status">
                    <p className="setup-hint-title">{t.regHintTitle}</p>
                    <ul>
                      {registroHints.map((hint) => (
                        <li key={hint}>{hint}</li>
                      ))}
                    </ul>
                  </div>
                ) : null}
              </>
            ) : null}

            {step === "terminos" ? (
              <div className="setup-terms-layout">
                <h1>{t.termsTitle}</h1>
                <p className="setup-note">{t.termsNote}</p>
                <div className="setup-terms">{terms}</div>
                <label className="setup-terms-accept">
                  <input type="checkbox" checked={accepted} onChange={(event) => setAccepted(event.target.checked)} />
                  <span className="setup-terms-box" aria-hidden="true">
                    <svg viewBox="0 0 20 20">
                      <path d="M4.8 10.4 8.2 13.8 15.2 6.4" fill="none" stroke="currentColor" strokeWidth="2.4" strokeLinecap="round" strokeLinejoin="round" />
                    </svg>
                  </span>
                  <span>{t.termsAccept}</span>
                </label>
              </div>
            ) : null}

            {step === "bienvenida" ? (
              <div className="setup-welcome">
                <span className="setup-hero">
                  <Mascot pose="idle" kind={mascot} />
                </span>
                <h1>{t.welcomeTitle}</h1>
                <p className="setup-note">{fill(t.welcomeNote, { name })}</p>
                <p className="setup-note soft">{fill(t.welcomeBody, { name })}</p>
                <p className="setup-version">{versionText}</p>
              </div>
            ) : null}

            {error ? <p className="setup-error">{error}</p> : null}
          </motion.div>
        </AnimatePresence>

        <footer className="setup-actions">
          {index > 0 && step !== "bienvenida" ? (
            <button type="button" className="setup-secondary" onClick={() => go(steps[index - 1])} disabled={busy}>
              {t.back}
            </button>
          ) : <span />}
          <button
            type="button"
            className="setup-primary"
            disabled={!canNext || busy || keysBusy}
            onClick={() => void continueFrom()}
          >
            {step === "claves"
              ? keysBusy
                ? t.checking
                : t.check
              : step === "registro" && busy
                ? t.regSending
                : step === "bienvenida"
                  ? t.finish
                  : t.next}
          </button>
        </footer>
        <p className="setup-foot" data-softwcloud-credit="1">
          <span>{versionText}</span>
          <span aria-hidden="true">·</span>
          <a href="https://softwcloud.com/" target="_blank" rel="noopener noreferrer">softwcloud.com</a>
        </p>
      </div>
    </div>
  );
}
