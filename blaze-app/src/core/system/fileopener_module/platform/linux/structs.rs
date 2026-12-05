use crate::core::system::fileopener_module::error::{OpenerError, OpenerResult};
use std::{fs::File, io::Read, path::Path};

/// Clasificación del tipo de archivo usada para evaluar riesgos antes de abrir o ejecutar
#[derive(Debug, Clone, PartialEq)]
pub enum OpenerFileKind {
    /// Paquete ejecutable AppImage. El campo indica la versión detectada, sea `1, 2` o `0` si se ha inferido por extensión
    AppImage(u8),
    /// Binario ejecutable en formato ELF
    ElfExecutable,
    /// Script de shell POSIX (incluye instaladores `run`)
    ShellScript,
    /// Script de python
    PythonScript,
    /// Script de Ruby
    RubyScript,
    /// Script de Perl
    PerlScript,
    /// Script ejecutado mediante un entorno javascript, typescript (`node`, `deno`, `bun`)
    NodeScript,
    /// Archivo con shebang cuyo intérprete no pertenece a los lenguajes conocidos
    OtherScript,
    /// Documento, imagen, audio, archivo comprimido, etc.
    Data,
    /// Archivo de entrada de escritorio freedesktop
    DesktopEntry,
    /// Tipo no reconocido a partir de magic bytes o extensiones soportadas
    Unknown,
}

impl OpenerFileKind {
    /// Indica si el tipo conlleva ejecución directa o lanzamiento
    /// de comandos `(binarios, scripts o .desktop)`
    pub fn is_exe_like(&self) -> bool {
        self.is_script() || self.is_directly_executable() || matches!(self, Self::DesktopEntry)
    }

    /// Indica si el archivo es de un tipo de datos pasivos ([`Self::Data`])
    pub fn is_data(&self) -> bool {
        matches!(self, Self::Data)
    }

    /// Indica si el archivo es un script interpretado
    pub fn is_script(&self) -> bool {
        matches!(
            self,
            Self::ShellScript
                | Self::PythonScript
                | Self::RubyScript
                | Self::PerlScript
                | Self::NodeScript
                | Self::OtherScript
        )
    }

    /// Indica si es un binario nativo o autocontenido ejecutable directamente ([`Self::AppImage`] o [`Self::ElfExecutable`])
    pub fn is_directly_executable(&self) -> bool {
        matches!(self, Self::AppImage(_) | Self::ElfExecutable)
    }

    /// Lee hasta los primeros 512 bytes de un archivo para inspeccionar
    /// su cabecera
    ///
    /// # Errores:
    ///
    /// Devuelve [`OpenerError::IsNotAFile`] si el `path` apunta a un directorio,
    /// enlace simbólico o cualquier entrada que no sea la de un archivo regular.
    /// `is_file` y [`OpenerError::Io`] si falla la consulta de metadatos, la apertura o la lectura
    pub fn read_header(path: &Path) -> OpenerResult<Vec<u8>> {
        let meta = std::fs::metadata(path).map_err(|e| OpenerError::Io {
            path: path.into(),
            msg: "Ha ocurrido un error leyendo la metadata".into(),
            source: e,
        })?;

        if !meta.file_type().is_file() {
            return Err(OpenerError::IsNotAFile);
        }

        let file = File::open(path).map_err(|e| OpenerError::Io {
            path: path.into(),
            msg: "Ha ocurrido un error al abrir el archivo".into(),
            source: e,
        })?;
        let mut buf = Vec::with_capacity(512);
        file.take(512)
            .read_to_end(&mut buf)
            .map_err(|e| OpenerError::Io {
                path: path.into(),
                msg: "Ha ocurrido un error al leer el archivo".into(),
                source: e,
            })?;
        Ok(buf)
    }

    /// Clasifica el contenido de un archivo a partir de los bytes inciales de su cabecera
    ///
    /// Evalúa las firmas en orde de prioridad: binarios ([`Self::ElfExecutable`], [`Self::AppImage`]), líneas shebang (`#!`), números mágicos de formatos de
    /// datos conocidos y cabeceras (`[Desktop Entry]`)
    pub fn detect_content(buf: &[u8]) -> Self {
        if buf.starts_with(b"\x7fELF") {
            return match buf.get(8..11) {
                Some([0x41, 0x49, 0x02]) => Self::AppImage(2),
                Some([0x41, 0x49, 0x01]) => Self::AppImage(1),
                _ => Self::ElfExecutable,
            };
        }
        if buf.starts_with(b"#!") {
            return Self::classify_shebang(buf);
        }
        if buf.starts_with(&[
            0x89,
            b'P',
            b'N',
            b'G',
            0x0D,
            0x0A,
            0x1A,
            0x0A
            ]) // PNG
            || buf.starts_with(&[0xFF, 0xD8, 0xFF]) // JPEG
            || buf.starts_with(b"%PDF") // PDF
            || buf.starts_with(b"PK\x03\x04")
            || buf.starts_with(b"PK\x05\x06")
            || buf.starts_with(b"PK\x07\x08") // ZIP / docx / jar / odt / xlsx
            || buf.starts_with(&[
                0xD0,
                0xCF,
                0x11,
                0xE0,
                0xA1,
                0xB1,
                0x1A,
                0xE1
                ]) // OLE2 (doc/xls/ppt)
            || buf.starts_with(b"GIF87a")
            || buf.starts_with(b"GIF89a") // GIF
            || buf.starts_with(b"BM") // BMP
            || (
                buf.len() >= 12 && buf.starts_with(b"RIFF") && &buf[8..12] == b"WEBP"
            )
            || buf.starts_with(b"\x1f\x8b")
        // gzip
        {
            return Self::Data;
        }
        if Self::is_desktop_entry(buf) {
            return Self::DesktopEntry;
        }

        Self::Unknown
    }

    /// Determina si un archivo es de tipo entrada de escritorio freedesktop
    /// mediante su cabecera
    fn is_desktop_entry(buf: &[u8]) -> bool {
        let text = String::from_utf8_lossy(buf);
        let text = text.trim_start_matches("\u{feff}"); // BOM
        for line in text.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with("#") {
                continue;
            }
            return l == "[Desktop Entry]";
        }
        false
    }

    /// Infiere el [`OpenerFileKind`] a partir de una extensión sin punto inicial sin distinguir mayúsculas
    pub fn from_extension(ext: &str) -> Self {
        match ext.to_lowercase().as_str() {
            // La versión de AppImage solo puede determinarse inspeccionando el contenido ELF
            "appimage" => Self::AppImage(0),
            "sh" | "bash" | "ksh" | "zsh" | "fish" => Self::ShellScript,
            "py" => Self::PythonScript,
            "rb" => Self::RubyScript,
            "pl" => Self::PerlScript,
            "js" | "ts" | "mjs" | "cjs" => Self::NodeScript,
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "tiff" | "tif" | "pdf"
            | "doc" | "docx" | "odt" | "xlsx" | "pptx" | "ods" | "odp" | "zip" | "jar" | "tar"
            | "gz" | "xz" | "7z" | "rar" | "bz2" | "txt" | "md" | "log" | "csv" | "json"
            | "xml" | "html" | "mp3" | "mp4" | "wav" | "ogg" | "flac" | "mkv" | "avi" | "mov" => {
                Self::Data
            }
            "run" => Self::ShellScript,
            "desktop" => Self::DesktopEntry,
            _ => Self::Unknown,
        }
    }

    /// Determina el [`OpenerFileKind`] a partir de la última extensión del `path`
    ///
    /// Devuelve [`Self::Unknown`] si la ruta carece de extensión o esta no es UTF-8 válido
    pub fn detect_by_extension(path: &Path) -> Self {
        path.extension()
            .and_then(|e| e.to_str())
            .map(Self::from_extension)
            .unwrap_or(OpenerFileKind::Unknown)
    }

    /// Extrae el nombre del intérprete efectivo de la primera línea de un shebang (`#!`)
    ///
    /// Devuelve `None` si `buf` no comienza por `#!` o no contiene ningún token
    /// comando tras resolver posibles invocaciones mediante `env`, como `«#!/usr/bin/env -S python3»`
    fn shebang_interpreter(buf: &[u8]) -> Option<String> {
        let end = buf.iter().position(|&b| b == b'\n').unwrap_or(buf.len());
        let line = String::from_utf8_lossy(&buf[..end]);

        // quita «#!» y los espacios iniciales
        let rest = line.strip_prefix("#!")?.trim_start();
        // primer token de nomre o ruta del intérprete
        let mut tokens = rest.split_whitespace();
        let first = tokens.next()?;

        // el nombre base de la ruta por ejemplo «/bin/bash» que pasa a ser «bash»
        let mut interpreter = first.rsplit("/").next().unwrap_or(first);

        // en invocaciones tipo «#!/usr/bin/env -S python3», omite opciones y
        // variables hasta dar con el nombre real del comando
        if interpreter == "env" {
            loop {
                let tok = tokens.next()?;
                match tok {
                    "-S" | "-i" | "-0" | "-v" => continue,
                    "-u" | "-C" => {
                        tokens.next();
                    }
                    t if t.contains("=") => continue,
                    t => {
                        interpreter = t;
                        break;
                    }
                }
            }
        }

        Some(interpreter.to_string())
    }

    /// Clasifica un script según el intérprete extraído de su línea shebang
    ///
    /// Si no puede determinar el intérprete o no coincide con ninguno de los lenguajes
    /// reconocidos, devuelve [`OpenerFileKind::OtherScript`]
    fn classify_shebang(buf: &[u8]) -> OpenerFileKind {
        let Some(interpreter) = Self::shebang_interpreter(buf) else {
            return Self::OtherScript;
        };

        // quita el sufijo de versión, por ejemplo «python3.x» a «python»
        let base = interpreter
            .split(|c: char| c.is_ascii_digit())
            .next()
            .unwrap_or(&interpreter);

        match base {
            "sh" | "bash" | "zsh" | "dash" | "ksh" | "fish" => Self::ShellScript,
            "python" | "python3" | "pypy" => Self::PythonScript,
            "ruby" | "jruby" => Self::RubyScript,
            "perl" => Self::PerlScript,
            "node" | "nodejs" | "deno" | "bun" => Self::NodeScript,
            _ => Self::OtherScript,
        }
    }
}
