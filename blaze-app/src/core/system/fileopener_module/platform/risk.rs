use crate::core::system::fileopener_module::platform::linux::structs::OpenerFileKind;
use std::path::Path;

/// Indicador individual de riesgo detectado al analizar un archivo antes de abrirlo
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Signal {
    /// El tipo inferido por la extensión no coincide con el contenido real detectado
    ExtensionMismatch,
    /// El nombre posee doble extensión, ya sea de datos o de ejecutable (ej: `pdf.AppImage`)
    DoubleExtension,
    /// Contenido corresponde a un binario o script directamente ejecutable
    ExecutableContent,
    /// Contenido corresponde a una entrada `.desktop` de freedesktop
    DesktopFile,
    /// El contenido del archivo es inaccesible o no se puede leer
    Unreadable,
    /// El nombre contiene caracteres de control o marcas Unicode engañosas
    SuspiciousName,
}

impl Signal {
    /// Clave i18n asociada a las señales para mostrarla en ui
    pub fn token(&self) -> Box<str> {
        match self {
            Self::ExtensionMismatch => "opener_signal.extension_mismatch".into(),
            Self::DoubleExtension => "opener_signal.double_extension".into(),
            Self::ExecutableContent => "opener_signal.executable_content".into(),
            Self::DesktopFile => "opener_signal.desktop_file".into(),
            Self::Unreadable => "opener_signal.unreadable".into(),
            Self::SuspiciousName => "opener_signal.suspicious_name".into(),
        }
    }
}

impl Signal {
    /// Indica si la señal implica capacidad de ejecución o si puede lanzar comandos
    pub fn runs_code(&self) -> bool {
        match self {
            Self::ExecutableContent => true,
            Self::DesktopFile => true,
            Self::DoubleExtension => false,
            Self::ExtensionMismatch => false,
            Self::Unreadable => false,
            Self::SuspiciousName => false,
        }
    }

    /// Indica si la señal sugiere un intento de ocultar el tipo real del archivo mediante su nombre
    pub fn disguises(&self) -> bool {
        match self {
            Self::ExecutableContent => false,
            Self::DesktopFile => false,
            Self::DoubleExtension => true,
            Self::ExtensionMismatch => true,
            Self::Unreadable => false,
            Self::SuspiciousName => true,
        }
    }
}

/// Nivel de riesgo agregado calculado a partir de las [`Signal`] detectadas
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Risk {
    /// Sin señales de riesgo. El archivo puede abrirse directamente
    Low,
    /// Ejecución sin disfracez, nombre o extensión engañosas sin ejecución directa o archivo ilegible
    Suspicious,
    /// Combina capacidad de ejecución, con algún indicio de ocultación
    Dangerous,
}

impl Risk {
    /// Clave i18n para el título del diálogo de confirmación
    pub fn title_token(&self) -> Box<str> {
        match self {
            Self::Low => "opener_needsconf.title_low".into(),
            Self::Suspicious => "opener_needsconf.title_suspicious".into(),
            Self::Dangerous => "opener_needsconf.title_dangerous".into(),
        }
    }

    /// Clave i18n para el cuerpo descriptivo del diálogo de confirmación
    pub fn body_token(&self) -> Box<str> {
        match self {
            Self::Low => "opener_needsconf.body_low".into(),
            Self::Suspicious => "opener_needsconf.body_suspicious".into(),
            Self::Dangerous => "opener_needsconf.body_dangerous".into(),
        }
    }
}

/// Resultado de la evaluación de seguridad de un archivo antes de decidir como abrirlo
#[derive(Debug, PartialEq, Clone)]
pub struct Verdict {
    /// Clasificación global de riesgo derivada de [`Self::signal`]
    pub risk: Risk,
    /// Lista sin duplicados de señales detectadas durante el análisis
    pub signal: Vec<Signal>,
}

impl Verdict {
    /// Indica si debe solicitarse confirmación al usuario antes de continuar
    pub fn needs_confirmation(&self) -> bool {
        !matches!(self.risk, Risk::Low)
    }

    /// Evalúa un archivo combinando su tipo por contenido, el tipo por extensión y por ruta
    ///
    /// Si `content` es `None`, se registra [`Signal::Unreadable`] y se omiten las
    /// comprobaciones de discrepancia entre contenido y extensión
    pub fn evaluate(
        content: Option<&OpenerFileKind>,
        name: &OpenerFileKind,
        path: &Path,
    ) -> Verdict {
        let mut signal = Vec::new();

        match content {
            Some(c) => Self::signals_for(&mut signal, c, name),
            None => Self::push_unique(&mut signal, Signal::Unreadable),
        }

        Self::double_extension(&mut signal, path);
        Self::suspicious_name(&mut signal, path);

        let risk = Self::risk_for(&signal);
        Verdict { risk, signal }
    }

    /// Comprueba si un caracter es de control o pertenece a marcas Unicode
    /// invisibles o direccionales usadas habitualmente para falsificar extensiones
    pub fn is_deceptive_char(c: char) -> bool {
        c.is_control()
            || matches!(
                c,
                '\u{061C}' // ALM
                | '\u{200B}' // espacio con 0 de ancho
                | '\u{200E}' | '\u{200F}' // LRM, RLM
                | '\u{202A}'..='\u{202E}' // LRE, RLE, PDF, LRO, RLO
                | '\u{2060}' // word joiner
                | '\u{2066}'..='\u{2069}' // LRI, RLI, FSI, PDI
                | '\u{FEFF}' // espacio de ancho sin salto BOM
                | '\u{00AD}' // soft hyphen
                | '\u{034F}' // combining grapheme joiner
                | '\u{180E}' // separador de vocales mongol
                | '\u{2028}' | '\u{2029}' // separador de línea
                | '\u{2061}'..='\u{2064}' // operadores matemáticos invisibles
                | '\u{206A}'..='\u{206F}' // formatos deprecados
                | '\u{FFF9}'..='\u{FFFB}' // interlinear annotation
                | '\u{E0000}'..='\u{E007F}' // tag chars
                | '\u{115F}' | '\u{1160}' // fillers choseong, junseong
                | '\u{3164}' // filler hangul
                | '\u{FFA0}' // filler de ancho medio hangul
            )
    }

    fn suspicious_name(signals: &mut Vec<Signal>, path: &Path) {
        let Some(file_name) = path.file_name() else {
            return;
        };

        // los nombres que no son utf-8 válido se consideran sospechosos
        let Some(name) = file_name.to_str() else {
            Self::push_unique(signals, Signal::SuspiciousName);
            return;
        };

        if name.chars().any(Self::is_deceptive_char) {
            Self::push_unique(signals, Signal::SuspiciousName);
        }
    }

    /// Detecta nombres con doble extensión comparando si las últimas dos son
    /// ejecutables o de datos
    ///
    /// Ignora los puntos iniciales y segmentos vacíos como «`..`»
    pub(super) fn double_extension(signals: &mut Vec<Signal>, path: &Path) {
        let Some(file_name) = path.file_name() else {
            return;
        };
        let name = file_name.to_string_lossy();

        // se omite el primer segmento y se recortan los puntos extremos
        // paara que archivos ocultos como `.bashrc` no se interpreten como extensiones
        let kinds: Vec<OpenerFileKind> = name
            .trim_matches('.')
            .split(".")
            .skip(1)
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(OpenerFileKind::from_extension)
            .collect();

        let Some((last, before)) = kinds.split_last() else {
            return;
        };

        if last.is_exe_like() && before.iter().any(|f| f.is_data()) {
            Self::push_unique(signals, Signal::DoubleExtension);
        }

        if last.is_data() && before.iter().any(|f| f.is_exe_like()) {
            Self::push_unique(signals, Signal::DoubleExtension);
        }
    }

    /// Añade una señal sin duplicar en caso de que ya exista esa señal
    fn push_unique(signals: &mut Vec<Signal>, s: Signal) {
        if !signals.contains(&s) {
            signals.push(s);
        }
    }

    /// Añade señales derivadas de comparar el tipo detectado
    /// por contenido frente al de la extensión
    pub fn signals_for(signals: &mut Vec<Signal>, content: &OpenerFileKind, name: &OpenerFileKind) {
        if content.is_directly_executable() {
            Self::push_unique(signals, Signal::ExecutableContent);
            if *name != OpenerFileKind::Unknown && !name.is_directly_executable() {
                Self::push_unique(signals, Signal::ExtensionMismatch);
            }
        }

        if name.is_directly_executable()
            && *content != OpenerFileKind::Unknown
            && !content.is_directly_executable()
        {
            Self::push_unique(signals, Signal::ExtensionMismatch);
        }

        // un «.AppImage» cuyo contenido no se reconoce como «ELF, AppImage» válido
        // sigue siendo sospechoso
        if *content == OpenerFileKind::Unknown && *name == OpenerFileKind::AppImage(0) {
            Self::push_unique(signals, Signal::ExtensionMismatch);
        }

        if content.is_script() && name.is_data() {
            Self::push_unique(signals, Signal::ExtensionMismatch);
        }

        if content.is_data() && name.is_script() {
            Self::push_unique(signals, Signal::ExtensionMismatch);
        }

        if *name == OpenerFileKind::DesktopEntry
            && *content != OpenerFileKind::DesktopEntry
            && *content != OpenerFileKind::Unknown
        {
            Self::push_unique(signals, Signal::ExtensionMismatch);
        }

        if *content == OpenerFileKind::DesktopEntry {
            Self::push_unique(signals, Signal::DesktopFile);
            if *name != OpenerFileKind::Unknown && *name != OpenerFileKind::DesktopEntry {
                Self::push_unique(signals, Signal::ExtensionMismatch);
            }
        }
    }

    /// Calcula el [`Risk`] agregadi combinando si alguna señal ejecuta código
    /// y si se disfraza el archivo
    pub fn risk_for(signals: &[Signal]) -> Risk {
        let runs_code = signals.iter().any(Signal::runs_code);
        let disguised = signals.iter().any(Signal::disguises);

        match (runs_code, disguised) {
            (true, true) => Risk::Dangerous,
            (false, false) if signals.is_empty() => Risk::Low,
            _ => Risk::Suspicious,
        }
    }
}

/// Acción resultante tras evaluar el riesgo y la intención de apertura del archivo
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenIntent {
    /// Requiere preguntar al usuario antes de abrir o ejecutar
    Ask,
    /// Ejecutar directamente como binario, script o lanzador
    Execute,
    /// Abrir con la aplicación asociada por defecto sin ejecución directa
    OpenNormal,
}

#[cfg(test)]
mod test {
    use super::*;
    use std::sync::Arc;

    const ELF: &[u8] = b"\x7fELF\x02\x01\x00\x00\x00\x00\x00\x00";
    const APPIMAGE: &[u8] = b"\x7fELF\x02\x01\x00\x00AI\x02";
    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    const DESKTOP: &[u8] = b"[Desktop Entry]\nName=x\n";

    // ejecuta la evaluación completa simulando la detección real
    // a partir del nombre y cabecera
    fn check(file_name: &str, bytes: &[u8]) -> Verdict {
        let path = Arc::from(Path::new(file_name));
        let content = OpenerFileKind::detect_content(bytes);
        let name = OpenerFileKind::detect_by_extension(&path);
        Verdict::evaluate(Some(&content), &name, &path)
    }

    #[test]
    fn elf_disguised_as_png() {
        let v = check("foto.png", ELF);
        assert_eq!(v.risk, Risk::Dangerous);
        assert!(v.signal.contains(&Signal::ExtensionMismatch));
    }

    #[test]
    fn legitimate_png() {
        let v = check("foto.png", PNG);
        assert_eq!(v.risk, Risk::Low);
        assert!(v.signal.is_empty());
    }

    #[test]
    fn double_extension_executable() {
        let v = check("factura.pdf.AppImage", APPIMAGE);
        assert_eq!(v.risk, Risk::Dangerous);
    }

    // verifica que distintas reglas que coinciden en discrepancia,
    // no emitan señales duplicadas
    #[test]
    fn no_duplicate_signals() {
        let v = check("x.AppImage", DESKTOP);
        let n = v
            .signal
            .iter()
            .filter(|s| **s == Signal::ExtensionMismatch)
            .count();
        assert_eq!(n, 1);
    }

    #[test]
    fn hidden_rtlo() {
        let v = check("foto\u{202E}gnp.exe", ELF);
        assert!(v.signal.contains(&Signal::SuspiciousName));
        assert_eq!(v.risk, Risk::Dangerous);
    }

    // un carácter direccional en un archivo de datos legítimo debe marcar sospecha, no peligro
    #[test]
    fn weird_name_legit() {
        let v = check("foto\u{202E}gnp.exe", PNG);
        assert!(v.signal.contains(&Signal::SuspiciousName));
        assert_eq!(v.risk, Risk::Suspicious);
    }

    // en unix los nombres de ruta pueden contener bytes arbitrarios no UTF-8
    #[test]
    fn no_utf8_name() {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

        let path = Path::new(OsStr::from_bytes(b"foto\xff.png"));
        let name = OpenerFileKind::detect_by_extension(path);
        let v = Verdict::evaluate(Some(&OpenerFileKind::Unknown), &name, path);

        assert!(v.signal.contains(&Signal::SuspiciousName));
        assert_eq!(v.risk, Risk::Suspicious);
    }

    #[test]
    fn deceptive_chars() {
        // Control
        assert!(Verdict::is_deceptive_char('\t'), "TAB");
        assert!(Verdict::is_deceptive_char('\n'), "Line feed");
        assert!(Verdict::is_deceptive_char('\u{0000}'), "Null");
        assert!(Verdict::is_deceptive_char('\u{007F}'), "Delete");
        assert!(Verdict::is_deceptive_char('\u{0085}'), "Next line");

        // Unicode bidireccional
        assert!(Verdict::is_deceptive_char('\u{202A}'), "Left to right");
        assert!(Verdict::is_deceptive_char('\u{202B}'), "Right to left");
        assert!(
            Verdict::is_deceptive_char('\u{202C}'),
            "Pop directional formating"
        );
        assert!(
            Verdict::is_deceptive_char('\u{202D}'),
            "Left to right override"
        );
        assert!(
            Verdict::is_deceptive_char('\u{202E}'),
            "Right to left override"
        );
        assert!(
            Verdict::is_deceptive_char('\u{2066}'),
            "Left to right isolate"
        );
        assert!(
            Verdict::is_deceptive_char('\u{2067}'),
            "Right to left isolate"
        );
        assert!(
            Verdict::is_deceptive_char('\u{2068}'),
            "First strong isolate"
        );
        assert!(
            Verdict::is_deceptive_char('\u{2069}'),
            "Pop directional isolate"
        );

        // Legítimos en persa, hindi y emojis: NO deben marcarse
        assert!(!Verdict::is_deceptive_char('\u{200D}'), "ZWJ");
        assert!(!Verdict::is_deceptive_char('\u{200C}'), "ZWNJ");
        assert!(!Verdict::is_deceptive_char(' '), "espacio normal");
        assert!(!Verdict::is_deceptive_char('.'), "punto");

        // Marcas sueltas
        assert!(Verdict::is_deceptive_char('\u{061C}'), "ALM árabe");
        assert!(Verdict::is_deceptive_char('\u{200B}'), "Zero width space");
        assert!(Verdict::is_deceptive_char('\u{200E}'), "Left to right mark");
        assert!(Verdict::is_deceptive_char('\u{200F}'), "Right to left mark");
        assert!(Verdict::is_deceptive_char('\u{2060}'), "word joiner");
        assert!(Verdict::is_deceptive_char('\u{FEFF}'), "Byte order mark");

        // Acentos y ñ
        assert!(!Verdict::is_deceptive_char('ñ'));
        assert!(!Verdict::is_deceptive_char('á'));
        assert!(!Verdict::is_deceptive_char('é'));

        // ASCII
        assert!(!Verdict::is_deceptive_char('a'));
        assert!(!Verdict::is_deceptive_char('0'));
        assert!(!Verdict::is_deceptive_char('_'));
    }

    #[test]
    fn double_extension_last_executes() {
        let cases = [
            ("factura.pdf.AppImage", true),
            ("foto.png.sh", true),
            // La extensión final es de datos
            ("script.sh.txt", false),
            ("setup.exe.zip", false),
            ("archive.tar.gz", false),
            ("run.sh", false),
            // el punto inicial no cuenta como separador de extensión
            (".bashrc", false),
            ("factura.pdf.desktop", true),
            // ninguno de los segmentos previos es de datos
            ("installer.AppImage.desktop", false),
            ("myapp.version.desktop", false),
        ];

        for (name, expected) in cases {
            let mut signals = vec![];
            Verdict::double_extension(&mut signals, Path::new(name));
            assert_eq!(
                signals.contains(&Signal::DoubleExtension),
                expected,
                "{name}"
            );
        }
    }

    #[test]
    fn double_extension_punctuation_and_case() {
        let probe = |name: &str| -> bool {
            let mut signals = vec![];
            Verdict::double_extension(&mut signals, Path::new(name));
            signals.contains(&Signal::DoubleExtension)
        };

        for name in [
            "factura.pdf..AppImage", // punto extra
            "factura.pdf.AppImage",  // control
            "factura.PDF.APPIMAGE",  // uppercase
            "foto.png..sh",          // punto extra script
            "foto.png.sh",           // control script
            "foto.png.sh ",          // espacio final
            "factura.pdf .AppImage", // espacio antes del punto
            "factura.pdf.AppImage.", // punto al final
        ] {
            assert!(probe(name), "{name}");
        }

        // Limite conocido: double_extension no detecta homoglifos
        // la protección recae en la inspección de contenido

        for name in [
            "archive.tar.gz",
            "myapp.version.desktop",
            "my.app.1.0.desktop",
            "report.final.pdf",
            "run.sh",
        ] {
            assert!(!probe(name), "{name} no es una doble extensión");
        }
    }

    // ZWSP impide reconocer «.AppImage» por extensión, pero mantiene la señal
    // de ocultación para que, junto con el contenido ELF el riesgo escale
    // igualmente a «Dangerous»
    #[test]
    fn zwsp_escalated_dangerous() {
        let v = check("factura.pdf.AppImage\u{200B}", ELF);
        assert!(v.signal.contains(&Signal::SuspiciousName));
        assert_eq!(v.risk, Risk::Dangerous);
    }

    // Aunque los homoglifos («l» latina, «А» cirílica o el ancho completo)
    // evaden «DoubleExtension», «detect_by_extension» devuelve «Unknown» y dispara «ExtensionMismatch» frente al ELF
    #[test]
    fn elf_with_deceptive_name_is_never_low() {
        for name in [
            "factura.pdf.Applmage",
            "factura.pdf.АррImage",
            "factura.pdf.ＡＰＰＩＭＡＧＥ",
            "factura.pdf.AppImage\u{200B}",
        ] {
            // sea cual sea el truco del nombre, un elf nunca será low
            assert_ne!(check(name, ELF).risk, Risk::Low, "{name}");
        }
    }

    #[test]
    fn only_low_skips_confirmation() {
        for (risk, expected) in [
            (Risk::Low, false),
            (Risk::Suspicious, true),
            (Risk::Dangerous, true),
        ] {
            let v = Verdict {
                risk,
                signal: vec![],
            };
            assert_eq!(v.needs_confirmation(), expected, "{risk:?}");
        }
    }
}
