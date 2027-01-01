//! What the window says, in English or in Spanish. The texts are in English all over the program, and they are changed
//! when they are shown.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};

static SPANISH: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
thread_local! {
    /// The tests run at the same time, and each one has its own language.
    static MINE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn in_spanish() -> bool {
    #[cfg(test)]
    return MINE.get();
    #[cfg(not(test))]
    SPANISH.load(Relaxed)
}

fn set(spanish: bool) {
    #[cfg(test)]
    MINE.set(spanish);
    SPANISH.store(spanish, Relaxed);
}

/// The language that was chosen before, or else the one of the system.
pub fn start() {
    let chosen = file().and_then(|f| std::fs::read_to_string(f).ok());
    set(match chosen.as_deref().map(str::trim) {
        Some("es") => true,
        Some("en") => false,
        _ => system().starts_with("es"),
    });
}

/// It is remembered for the next time. If it cannot be written, it only lasts until it is closed.
pub fn choose(spanish: bool) {
    set(spanish);
    if cfg!(test) {
        return;
    }
    if let Some(file) = file() {
        let _ = file.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(file, if spanish { "es" } else { "en" });
    }
}

fn file() -> Option<PathBuf> {
    let folder = |name| std::env::var_os(name).filter(|f| !f.is_empty());
    let all = if cfg!(windows) {
        PathBuf::from(folder("APPDATA")?)
    } else if let Some(all) = folder("XDG_CONFIG_HOME") {
        all.into()
    } else {
        PathBuf::from(folder("HOME")?).join(".config")
    };
    Some(all.join("phonediskgrid").join("language"))
}

/// As "es_CL.UTF-8", or only its start.
#[cfg(not(windows))]
fn system() -> String {
    let names = ["LC_ALL", "LC_MESSAGES", "LANG"];
    let mut all = names.iter().filter_map(|n| std::env::var(n).ok());
    all.find(|l| !l.is_empty()).unwrap_or_default()
}

#[cfg(windows)]
fn system() -> String {
    // The lowest bits are the language, and the others the country.
    let language = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    if language & 0x3ff == 0x0a { "es" } else { "" }.into()
}

/// The same text in the language of the window. What is not of the program stays as it is.
pub fn t(words: &str) -> &str {
    static ALL: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| TABLE.iter().copied().collect());
    if !in_spanish() {
        return words;
    }
    ALL.get(words).copied().unwrap_or(words)
}

/// The same, with each `{}` changed by one of the parts. They stay as they are: they can be names of the phone.
pub fn say(words: &str, parts: &[&str]) -> String {
    let mut pieces = t(words).split("{}");
    let mut all = pieces.next().unwrap_or_default().to_owned();
    for (i, piece) in pieces.enumerate() {
        all += parts.get(i).unwrap_or(&"");
        all += piece;
    }
    all
}

/// A date like "3 Jul 2026, 12:45" with the name of its month.
pub fn months(date: &str) -> String {
    date.split(' ').map(t).collect::<Vec<_>>().join(" ")
}

/// In Spanish, 1,234.5 is written 1.234,5.
pub fn number(english: String) -> String {
    if !in_spanish() {
        return english;
    }
    let change = |c| match c {
        '.' => ',',
        ',' => '.',
        c => c,
    };
    english.chars().map(change).collect()
}

#[rustfmt::skip]
const TABLE: &[(&str, &str)] = &[
    // The window.
    ("Open Apple's full report", "Abrir el informe completo de Apple"),
    ("Settings", "Configuración"),
    ("Language", "Idioma"),
    ("Full report", "Informe completo"),
    ("See what is inside", "Ver qué hay dentro"),
    ("Scan again", "Analizar de nuevo"),
    ("Scan", "Analizar"),
    ("Example", "Ejemplo"),
    ("Close", "Cerrar"),
    ("Choose a file…", "Elegir un archivo…"),
    ("How to make one", "Cómo hacer uno"),
    ("Reading your phone…", "Leyendo tu teléfono…"),
    ("Opening the report…", "Abriendo el informe…"),
    ("Get Apple Devices", "Instalar Dispositivos Apple"),
    ("Got it", "Entendido"),
    ("Drop the report here", "Suelta el informe aquí"),
    ("No phone is plugged in", "No hay un teléfono conectado"),
    ("Phone", "Teléfono"),
    ("Android phone", "Teléfono Android"),
    ("Example iPhone", "iPhone de ejemplo"),
    ("Light colours", "Colores claros"),
    ("Dark colours", "Colores oscuros"),
    ("Deleting {}", "Eliminando {}"),
    ("{} files · {}", "{} archivos · {}"),
    ("{} of {}", "{} de {}"),
    ("of {}", "de {}"),
    ("free", "libres"),

    // How to make a report.
    ("Apple makes it on the iPhone.", "Lo hace Apple en el iPhone."),
    ("In Safari, sign in at developer.apple.com/feedback-assistant/profiles-and-logs", "En Safari, inicia sesión en developer.apple.com/feedback-assistant/profiles-and-logs"),
    ("Tap Profile in \"Disk Space Diagnostics (FSMetadata)\" for iOS", "Toca Profile en \"Disk Space Diagnostics (FSMetadata)\" para iOS"),
    ("Settings › Profile Downloaded › Install", "Configuración › Perfil descargado › Instalar"),
    ("Unplug the cable and turn on airplane mode", "Desconecta el cable y activa el modo de avión"),
    ("Settings › Privacy & Security › Analytics & Improvements › Snapshot filesystem metadata", "Configuración › Privacidad y seguridad › Análisis y mejoras › Snapshot filesystem metadata"),
    ("When it ends, plug the cable in and open it from \"Full report\"", "Cuando termine, conecta el cable y ábrelo desde \"Informe completo\""),

    // Before there is something to show.
    ("Connecting…", "Conectando…"),
    ("An iPhone needs Apple Devices", "Un iPhone necesita Dispositivos Apple"),
    ("If you already have it, open it.", "Si ya lo tienes, ábrelo."),
    ("An iPhone needs usbmuxd", "Un iPhone necesita usbmuxd"),
    ("Install it and plug the iPhone in again.", "Instálalo y conecta el iPhone de nuevo."),
    ("Restart the computer", "Reinicia el PC"),
    ("And plug the iPhone in again.", "Y conecta el iPhone de nuevo."),
    ("Plug the phone in", "Conecta el teléfono"),
    ("And unlock it.", "Y desbloquéalo."),
    ("Choose \"File transfer\" on the phone", "Elige \"Transferencia de archivos\" en el teléfono"),
    ("It is in its USB notification. If it asks, tap \"Allow\".", "Está en su notificación de USB. Si pregunta, toca \"Permitir\"."),
    ("Tap \"Trust\" on the iPhone", "Toca \"Confiar\" en el iPhone"),
    ("Unlock the iPhone", "Desbloquea el iPhone"),
    ("Plug the iPhone in again", "Conecta el iPhone de nuevo"),
    ("And tap \"Trust\".", "Y toca \"Confiar\"."),
    ("The phone is ready", "El teléfono está listo"),
    ("Could not connect to the phone", "No se pudo conectar con el teléfono"),
    ("On Android, choose \"File transfer\" too.", "En Android, elige además \"Transferencia de archivos\"."),

    // The grid, the list and the gallery.
    ("Everything", "Todo"),
    ("Grid", "Cuadros"),
    ("List", "Lista"),
    ("Gallery", "Galería"),
    ("Contents", "Contenido"),
    ("Biggest files", "Más grandes"),
    ("Map of the used space", "Cuadros del espacio usado"),
    ("About {}", "Sobre {}"),
    ("Copied", "Copiado"),
    ("Copy path", "Copiar ruta"),
    ("Delete it on the phone", "Eliminarlo en el teléfono"),
    ("Show in list", "Ver en la lista"),
    ("Show in grid", "Ver en los cuadros"),
    ("Show in gallery", "Ver en la galería"),
    ("Name", "Nombre"),
    ("Size", "Tamaño"),
    ("Share", "Parte"),
    ("Items", "Elementos"),
    ("Files", "Archivos"),
    ("Modified", "Modificado"),
    ("items", "elementos"),
    ("files", "archivos"),
    ("Sort by {}", "Ordenar por {}"),
    ("Open {}", "Abrir {}"),
    ("Close {}", "Cerrar {}"),
    ("Newest", "Recientes"),
    ("Biggest", "Grandes"),
    ("No photos or videos", "No hay fotos ni videos"),
    ("It cannot be played", "No se puede reproducir"),
    ("It cannot be opened", "No se puede abrir"),
    ("No picture", "Sin imagen"),
    ("Picture of {}", "Imagen de {}"),
    ("Big picture of {}", "Imagen grande de {}"),
    ("Small picture of {}", "Imagen pequeña de {}"),
    ("Previous", "Anterior"),
    ("Next", "Siguiente"),
    ("Pause", "Pausa"),
    ("Play", "Reproducir"),
    ("Sound on", "Activar sonido"),
    ("Sound off", "Quitar sonido"),
    ("Moment", "Momento"),

    // The names that the program gives.
    ("Photos and videos", "Fotos y videos"),
    ("Apps", "Apps"),
    ("System Data", "Datos del sistema"),
    ("System Data and others", "Datos del sistema y otros"),
    ("WhatsApp, iCloud Drive and system", "WhatsApp, iCloud Drive y sistema"),
    ("iOS and System Data", "iOS y datos del sistema"),
    ("Other files", "Otros archivos"),
    ("Apps and system", "Apps y sistema"),
    ("Files of apps", "Archivos de apps"),
    ("No detail", "Sin detalle"),
    ("Small files", "Archivos pequeños"),
    ("Photos", "Fotos"),
    ("Videos", "Videos"),
    ("Live Photos (video part)", "Live Photos (parte en video)"),
    ("Thumbnails", "Miniaturas"),
    ("Thumbnails and Photos data", "Miniaturas y datos de Fotos"),
    ("App", "App"),
    ("Data", "Datos"),
    ("Documents and data", "Documentos y datos"),
    ("Shared data", "Datos compartidos"),
    ("Extensions", "Extensiones"),
    ("Media", "Multimedia"),
    ("Game files", "Archivos del juego"),
    ("Own folder", "Carpeta propia"),
    ("Deleted cache not removed", "Caché eliminada que sigue ahí"),
    ("Unidentified app", "App sin identificar"),
    ("Siri, voices, languages and models (MobileAsset)", "Siri, voces, idiomas y modelos (MobileAsset)"),
    ("Music", "Música"),
    ("Voice memos", "Notas de voz"),
    ("Messages", "Mensajes"),
    ("Photos (app)", "Fotos (app)"),
    ("Mail", "Mail"),
    ("Safari", "Safari"),
    ("Notes", "Notas"),
    ("Maps", "Mapas"),
    ("Podcasts", "Podcasts"),
    ("Books", "Libros"),
    ("Without name", "Sin nombre"),

    // Where it is deleted on the phone, and what goes away with it.
    ("General", "General"),
    ("iPhone Storage", "Almacenamiento del iPhone"),
    ("Storage", "Almacenamiento"),
    ("Remove Download", "Eliminar descarga"),
    ("Recently Deleted", "Eliminados"),
    ("Voice Memos", "Notas de voz"),
    ("Clear History and Website Data", "Borrar historial y datos"),
    ("Storage and data", "Almacenamiento y datos"),
    ("Manage storage", "Administrar almacenamiento"),
    ("Bin", "Papelera"),
    ("Only the full report shows what is inside", "Solo el informe completo muestra lo que hay dentro"),
    ("Android does not show what is inside", "Android no muestra lo que hay dentro"),
    ("The report does not say what this is", "El informe no dice qué es esto"),
    ("The file stays in iCloud. Delete takes it away from there and from your other devices too.", "El archivo sigue en iCloud. Eliminar lo quita de ahí y también de tus otros dispositivos."),
    ("It cannot be deleted", "No se puede eliminar"),
    ("Left by a bug that Apple fixed in iOS 26.1", "Quedó por un error que Apple corrigió en iOS 26.1"),
    ("Only iOS can delete it", "Solo iOS puede eliminarlo"),
    ("It goes away with its photo. It takes its space until Recently Deleted is emptied.", "Se va con su foto. Ocupa su espacio hasta que se vacíe Eliminados."),
    ("It takes its space until Recently Deleted is emptied. With iCloud Photos, it goes away from your other devices too.", "Ocupa su espacio hasta que se vacíe Eliminados. Con Fotos en iCloud, se va también de tus otros dispositivos."),
    ("The biggest attachments can be deleted there.", "Ahí se pueden eliminar los adjuntos más grandes."),
    ("It also closes the sessions of the websites.", "También cierra las sesiones de los sitios web."),
    ("It is a part of iOS", "Es una parte de iOS"),
    ("To see its name, open the report with the iPhone plugged in", "Para ver su nombre, abre el informe con el iPhone conectado"),
    ("Offload App keeps the data. Delete App does not.", "Desinstalar app conserva los datos. Eliminar app no."),
    ("It takes its space until the bin is emptied. If it is synced with the cloud, it can go away from there too.", "Ocupa su espacio hasta que se vacíe la papelera. Si está sincronizado con la nube, puede irse también de ahí."),
    ("Clear cache keeps the data and the sessions. Clear data does not.", "Borrar caché conserva los datos y las sesiones. Borrar datos no."),

    // Deleting from here.
    ("Open", "Abrir"),
    ("Delete", "Eliminar"),
    ("Delete…", "Eliminar…"),
    ("Delete all of {}…", "Eliminar todo {}…"),
    ("Delete {}?", "¿Eliminar {}?"),
    ("Delete, not available", "Eliminar, no disponible"),
    ("Options of {}", "Opciones de {}"),
    ("Cancel", "Cancelar"),
    ("{}, with all its data. It cannot be recovered.", "{}, con todos sus datos. No se puede recuperar."),
    ("{}. It cannot be recovered. With iCloud Photos, it goes away from your other devices too.", "{}. No se puede recuperar. Con Fotos en iCloud, se va también de tus otros dispositivos."),
    ("{}, in {}. It cannot be recovered.", "{}, en {}. No se puede recuperar."),
    ("{} could need it.", "{} podría necesitarlo."),
    ("Only apps, photos and videos", "Solo apps, fotos y videos"),
    ("Only on the iPhone, in Photos", "Solo en el iPhone, en Fotos"),
    ("Only on the iPhone, in Files", "Solo en el iPhone, en Archivos"),
    ("It goes away with its photo", "Se va con su foto"),
    ("Choose one photo or video", "Elige una foto o un video"),
    ("iOS does not allow it", "iOS no lo permite"),
    ("Choose one app", "Elige una app"),
    ("This is only an example", "Esto es solo un ejemplo"),
    ("Scan the iPhone first", "Primero analiza el iPhone"),
    ("Plug the iPhone in", "Conecta el iPhone"),
    ("Another iPhone is plugged in", "Hay otro iPhone conectado"),
    ("The iPhone is being read", "Se está leyendo el iPhone"),
    ("Android does not allow it", "Android no lo permite"),
    ("Uninstall it on the phone", "Desinstálala en el teléfono"),
    ("Several files have this name", "Varios archivos tienen este nombre"),
    ("Choose one file", "Elige un archivo"),
    ("Scan the phone first", "Primero analiza el teléfono"),
    ("Another phone is plugged in", "Hay otro teléfono conectado"),
    ("The phone is being read", "Se está leyendo el teléfono"),
    ("Two apps have this name", "Dos apps tienen este nombre"),
    ("It came with iOS", "Vino con iOS"),
    ("The iPhone does not show it as an app", "El iPhone no la muestra como app"),

    // What went wrong.
    ("{} was not deleted: {}.", "{} no se eliminó: {}."),
    ("this is not the iPhone that was read", "este no es el iPhone que se leyó"),
    ("it is not of an iPhone", "no es de un iPhone"),
    ("the iPhone does not have it like that any more. Scan again", "el iPhone ya no lo tiene así. Analiza de nuevo"),
    ("iOS does not let it be read", "iOS no deja leerlo"),
    ("the iPhone said yes, but it is still there", "el iPhone dijo que sí, pero sigue ahí"),
    ("The iPhone did not delete {}. ({})", "El iPhone no eliminó {}. ({})"),
    ("it did not say why", "no dijo por qué"),
    ("it is taking too long: scan again to know if it did", "está tardando mucho: analiza de nuevo para saber si lo hizo"),
    ("Unplugged before knowing if {} was deleted. Scan again.", "Se desconectó antes de saber si {} se eliminó. Analiza de nuevo."),
    ("The iPhone was unplugged. Check the cable.", "Se desconectó el iPhone. Revisa el cable."),
    ("The iPhone did not say if {} was deleted. Scan again. ({})", "El iPhone no dijo si {} se eliminó. Analiza de nuevo. ({})"),
    ("Could not read the iPhone. Unlock it and check the cable. ({})", "No se pudo leer el iPhone. Desbloquéalo y revisa el cable. ({})"),
    ("the iPhone answered {}", "el iPhone respondió {}"),
    ("it does not show its photos. Unlock it and try again", "no muestra sus fotos. Desbloquéalo e intenta de nuevo"),
    ("the iPhone does not show it to this computer. If it is new or you have just plugged the iPhone in, wait a moment and try again. It can also be hidden, or deleted already", "el iPhone no lo muestra a este PC. Si es nuevo o acabas de conectar el iPhone, espera un momento e intenta de nuevo. También puede estar oculto, o ya eliminado"),
    ("the iPhone does not allow it, {}. With iCloud Photos on, it may only be possible on the iPhone", "el iPhone no lo permite, {}. Con Fotos en iCloud activado, puede que solo se pueda en el iPhone"),
    ("this Windows does not have what is needed for phones. In Settings, search for optional features and add the Media Feature Pack", "a este Windows le falta lo necesario para los teléfonos. En Configuración, busca características opcionales y agrega Media Feature Pack"),
    ("it is not sure which one it is on the iPhone", "no es seguro cuál es en el iPhone"),
    ("it has just changed on the iPhone. Try again", "acaba de cambiar en el iPhone. Intenta de nuevo"),
    ("it cannot be done from this computer", "no se puede hacer desde este PC"),
    ("the iPhone is not plugged in", "el iPhone no está conectado"),
    ("another program is using it. Eject it in the file manager and try again", "otro programa lo está usando. Expúlsalo en el administrador de archivos e intenta de nuevo"),
    ("another program is using it", "otro programa lo está usando"),
    ("this computer does not let this program use it", "este PC no deja que este programa lo use"),
    ("it does not have that mode now", "ahora no tiene ese modo"),
    ("it takes too long to answer", "tarda mucho en responder"),
    ("it was unplugged", "se desconectó"),
    ("it does not answer", "no responde"),
    ("it does not let it be read now, {}", "ahora no deja leerlo, {}"),
    ("it sent something that cannot be understood", "envió algo que no se entiende"),
    ("it stopped", "se detuvo"),
    ("it did not say which phone it is", "no dijo qué teléfono es"),
    ("it does not show its files now", "ahora no muestra sus archivos"),
    ("it does not show its files now. Choose \"File transfer\" on it", "ahora no muestra sus archivos. Elige \"Transferencia de archivos\" en él"),
    ("the phone does not have it there any more. Scan again", "el teléfono ya no lo tiene ahí. Analiza de nuevo"),
    ("it has changed on the phone. Scan again", "cambió en el teléfono. Analiza de nuevo"),
    ("the phone does not let a computer do it", "el teléfono no deja que lo haga un PC"),
    ("the phone does not allow it, {}", "el teléfono no lo permite, {}"),
    ("the phone said yes, but it is still there", "el teléfono dijo que sí, pero sigue ahí"),
    ("this is not the phone that was read", "este no es el teléfono que se leyó"),
    ("The phone was unplugged. Check the cable.", "Se desconectó el teléfono. Revisa el cable."),
    ("Plug the iPhone in to open its report.", "Conecta el iPhone para abrir su informe."),
    ("Could not read the phone. Unlock it and try again. ({})", "No se pudo leer el teléfono. Desbloquéalo e intenta de nuevo. ({})"),
    ("Could not read the phone: {}.", "No se pudo leer el teléfono: {}."),
    ("The phone did not say if {} was deleted. Scan again. ({})", "El teléfono no dijo si {} se eliminó. Analiza de nuevo. ({})"),
    ("The file is cut short or damaged: copy it again.", "El archivo está cortado o dañado: cópialo de nuevo."),
    ("It is a .zip: unpack it and open the file inside.", "Es un .zip: descomprímelo y abre el archivo que tiene dentro."),
    ("There is no report from Apple here. Its file name starts with \"FilesystemMeta\".", "Aquí no hay un informe de Apple. El nombre de su archivo empieza con \"FilesystemMeta\"."),
    ("This is: {}", "Esto es: {}"),
    ("The report has no files in a format that this program understands.", "El informe no tiene archivos en un formato que este programa entienda."),
    ("{} could not be read: {}", "No se pudo leer {}: {}"),

    // The months, as they are in a date.
    ("Jan", "ene"), ("Feb", "feb"), ("Mar", "mar"), ("Apr", "abr"), ("May", "may"), ("Jun", "jun"),
    ("Jul", "jul"), ("Aug", "ago"), ("Sep", "sept"), ("Oct", "oct"), ("Nov", "nov"), ("Dec", "dic"),
];

#[cfg(test)]
pub mod tests {
    use super::*;

    /// For the rest of this test.
    pub fn speak(spanish: bool) {
        choose(spanish);
    }

    /// If it is a text of the program that should be in Spanish.
    pub fn is_english(text: &str) -> bool {
        TABLE.iter().any(|(e, s)| *e == text && e != s)
    }

    /// The texts between quotes of a file of the program, without the ones of its tests.
    fn texts(code: &str) -> Vec<String> {
        let code = code.split("#[cfg(test)]\nmod tests").next().unwrap();
        let lines = code.lines().filter(|l| !l.trim_start().starts_with("//"));
        let code = lines.collect::<Vec<_>>().join("\n").replace("'\"'", "");
        let (mut all, mut now, mut escaped) = (vec![], None::<String>, false);
        for c in code.chars() {
            match (&mut now, c) {
                (None, '"') => now = Some(String::new()),
                (None, _) => {}
                (Some(text), c) if escaped => {
                    escaped = false;
                    match c {
                        'n' => text.push('\n'),
                        // The line goes on below.
                        '\n' => text.push('\u{1}'),
                        c => text.push(c),
                    }
                }
                (Some(_), '\\') => escaped = true,
                (Some(text), '"') => {
                    all.push(std::mem::take(text));
                    now = None;
                }
                (Some(text), ' ') if text.ends_with('\u{1}') => {}
                (Some(text), c) => {
                    if text.ends_with('\u{1}') {
                        text.pop();
                    }
                    text.push(c);
                }
            }
        }
        all
    }

    #[test]
    fn every_text_is_in_spanish_too() {
        let known: HashMap<_, _> = TABLE.iter().copied().collect();
        assert_eq!(known.len(), TABLE.len(), "one is twice");
        for (english, spanish) in TABLE {
            let holes = |text: &str| text.matches("{}").count();
            assert_eq!(holes(english), holes(spanish), "{english}");
        }
        // Names of things that are the same in all the languages, or that nobody reads.
        let same = [
            "English",
            "Español",
            "PhoneDiskGrid",
            "iPhone",
            "Android",
            "iCloud Drive",
            "a name that is not words",
            "{e}: {cause}",
            "{first} {turn}",
            "Path",
            "Container",
            "User",
            "Any",
        ];
        let mut missing = vec![];
        for (file, code) in [
            ("app", include_str!("app.rs")),
            ("viewer", include_str!("viewer.rs")),
            ("menu", include_str!("menu.rs")),
            ("gallery", include_str!("gallery.rs")),
            ("list", include_str!("list.rs")),
            ("widgets", include_str!("widgets.rs")),
            ("advice", include_str!("advice.rs")),
            ("pictures", include_str!("pictures.rs")),
            ("report", include_str!("report.rs")),
            ("phone", include_str!("phone.rs")),
            ("android", include_str!("phone/android.rs")),
            ("camera", include_str!("camera.rs")),
            ("camera on Linux", include_str!("camera/linux.rs")),
            ("camera on Windows", include_str!("camera/windows.rs")),
            ("mtp", include_str!("mtp.rs")),
            ("mtp on Linux", include_str!("mtp/linux.rs")),
        ] {
            for text in texts(code) {
                let letters = text.chars().filter(|c| c.is_alphabetic()).count();
                let words = text.contains(' ') && letters > 3 && !text.contains('%');
                let name = text.starts_with(|c: char| c.is_uppercase())
                    && text.chars().skip(1).all(|c| c.is_lowercase() || c == '…')
                    && letters > 2;
                if (words || name) && !known.contains_key(&*text) && !same.contains(&&*text) {
                    missing.push(format!("{file}: {text}"));
                }
            }
        }
        assert!(missing.is_empty(), "{}", missing.join("\n"));
    }

    #[test]
    fn numbers_and_dates_are_as_they_are_written_there() {
        use crate::tree::{count_text, percent_text, size_text};
        assert_eq!(size_text(1_550_000_000), "1.6 GB");
        assert_eq!(t("Settings"), "Settings");
        speak(true);
        assert_eq!(size_text(1_550_000_000), "1,6 GB");
        assert_eq!(count_text(1_076_286), "1.076.286");
        assert_eq!(percent_text(125, 1000), "12,5%");
        assert_eq!(months("3 Aug 2026, 12:45"), "3 ago 2026, 12:45");
        assert_eq!(t("Settings"), "Configuración");
        assert_eq!(t("My trip"), "My trip");
        let why = say("{} was not deleted: {}.", &["Music", t("it was unplugged")]);
        assert_eq!(why, "Music no se eliminó: se desconectó.");
    }
}
