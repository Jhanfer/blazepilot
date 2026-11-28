// Copyright 2026 Jhanfer
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

use crate::core::system::{
    fileopener_module::{
        error::{OpenerError, OpenerResult},
        platform::{
            linux::structs::OpenerFileKind,
            opener_trait::{AppIconSource, AppInfo, FileOpener},
            risk::Verdict,
        },
    },
    knowndirs::knowndirs_manager::KnownDirsManager,
};
use linicon::IconPath;
use lru::LruCache;
use parking_lot::Mutex;
use std::{
    collections::{HashMap, HashSet},
    num::NonZeroUsize,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
};
use tracing::{debug, error, warn};

/// Representación parseada de una entrada de aplicación freedesktop
#[derive(Debug, Clone)]
pub struct DesktopApp {
    /// nombre del archivo (ejemplo: `«zen.desktop»`), usado como identificador
    pub id: String,
    /// Nombre visible de la aplicación, localizado según el entorno cuando está disponible
    pub name: String,
    /// Línea de comando sin expandir de la clave `Exec` (puede inclur códigos de campo como `%f` o `%U`)
    pub exec: String,
    /// Valor crudo de la clave `Icon` (nombre del tema o ruta absoluta al icono)
    pub icon: Option<String>,
    /// Conjunto de tipos de `MIME` declarados en `MumeType`
    pub mimes: HashSet<String>,
}

impl From<&DesktopApp> for AppInfo {
    fn from(app: &DesktopApp) -> Self {
        AppInfo {
            id: app.id.clone(),
            name: app.name.clone(),
            icon: AppIconSource::None,
            is_default: false,
            is_recommended: false,
        }
    }
}

impl DesktopApp {
    fn to_app_info(&self, is_default: bool) -> AppInfo {
        AppInfo {
            id: self.id.clone(),
            name: self.name.clone(),
            icon: AppIconSource::Unresolved(self.icon.clone().unwrap_or_default()),
            is_default,
            is_recommended: false,
        }
    }

    /// Resuelve un nombre o ruta de icono a una ruta de archivo existente en el sistema
    ///
    /// Comprueba primero si `icon_name_or_path` es una ruta absoluta existente,
    /// que en caso contrario, consulta el tema de iconos freedesktop mediante `linicon` y recurre a una búsqueda flexible en los directorios estándar (`pixmaps` y `hicolor`)
    pub fn resolve_icon_path(icon_name_or_path: &str) -> AppIconSource {
        let p = Path::new(icon_name_or_path);

        if p.is_absolute() && p.exists() {
            return AppIconSource::Path(p.to_path_buf());
        }

        // extrae el nombre base por si el campo «Icon» incluye extensión o ruta relativa
        let icon_name = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(icon_name_or_path);

        if let Some(resolved) = Self::lookup_freedesktop(icon_name) {
            return AppIconSource::Path(resolved);
        }

        if let Some(resolved) = Self::search_common_locations(icon_name) {
            return AppIconSource::Path(resolved);
        }

        warn!("No se han encontrado iconos para: {icon_name}");
        AppIconSource::None
    }

    /// Método que usa linicon para buscar el icono en el sistema
    /// mediante su nombre
    fn lookup_freedesktop(icon_name: &str) -> Option<PathBuf> {
        use linicon::lookup_icon;

        lookup_icon(icon_name)
            .next()
            .and_then(|result| result.ok())
            .map(|icon: IconPath| icon.path)
    }

    /// Busca coincidencias parciales nomralizadas (sin «-», «_» ni «.») en
    /// rutas estándar cuando la resolución estricta del tema de iconos
    /// no devuelve los resultados
    fn search_common_locations(icon_name: &str) -> Option<PathBuf> {
        let mut icon_map = HashMap::new();
        let home = KnownDirsManager::get().home.clone();

        let locations = [
            "/usr/share/pixmaps",
            "/usr/share/icons/hicolor/scalable/apps",
            "/usr/share/icons/hicolor/48x48/apps",
            "/usr/share/icons/hicolor/64x64/apps",
            "/usr/share/icons/hicolor/128x128/apps",
            "/usr/share/icons/hicolor/32x32/apps",
            "/usr/local/share/icons",
            &format!("{}/.local/share/icons", home.display()),
        ];

        let extensions = ["svg", "png", "xmp"];

        for location in &locations {
            let dir = Path::new(location);
            if !dir.exists() {
                continue;
            }

            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let path = entry.path();

                    if let Some(ext) = path.extension().and_then(|e| e.to_str())
                        && !extensions.contains(&ext.to_lowercase().as_str())
                    {
                        continue;
                    }

                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                        let key = stem.to_lowercase().replace(['-', '_', '.'], "");
                        icon_map.entry(key).or_insert(path);
                    }
                }
            }
        }

        let search_target = icon_name.to_lowercase().replace(['-', '_', '.'], "");

        icon_map.iter().find_map(|(candidate, path)| {
            if candidate.contains(&search_target) || search_target.contains(candidate) {
                Some(path.clone())
            } else {
                None
            }
        })
    }
}

const MIME_CACHE_LIMIT: NonZeroUsize = NonZeroUsize::new(512).unwrap();
/// Clave de caché MIME que se invalida automáticamente cuando cambian las fechas
/// de modificación o el tamaño
#[derive(Hash, PartialEq, Eq)]
struct MimeCacheKey {
    path: Arc<Path>,
    modified: Option<std::time::SystemTime>,
    len: u64,
}

impl MimeCacheKey {
    fn try_from_path(path: Arc<Path>) -> Option<Self> {
        let (modified, len) = match std::fs::metadata(&path) {
            Ok(m) => match m.modified() {
                Ok(modi) => (modi, m.len()),
                Err(e) => {
                    warn!("Error obteniendo la última modificación: {e}");
                    return None;
                }
            },
            Err(e) => {
                warn!("Error obteniendo los metadatos: {e}");
                return None;
            }
        };
        Some(Self {
            path,
            modified: Some(modified),
            len,
        })
    }
}

/// Implementación de [`FileOpener`] para entornos Linux basada en estándares XDG
/// (`.desktop`, `mimeapps.list`, `xdg-mime` y `gtk-launch`)
pub struct LinuxOpener {
    apps: HashMap<String, Arc<DesktopApp>>,
    mime_defaults: HashMap<String, String>, // Mime - AppID
    mime_associations: HashMap<String, Vec<String>>, // Mime - [apps recomendadas]
    mime_removed: HashMap<String, Vec<String>>,
    mime_cache: Mutex<LruCache<MimeCacheKey, String>>,
}

impl FileOpener for LinuxOpener {
    /// Resuelve el tipo de MIME del archivo delegando a [`Self::resolve_mime`]
    fn get_mime(&self, path: Arc<Path>) -> String {
        self.resolve_mime(path)
    }

    /// Evalúa el nivel de riesgo del archivo cruzando el tipo detectado por cabecera
    /// con el tipo inferido por extensión
    ///
    /// Si la lectura de cabecera falla, continúa la evaluación usando únicamente la extensión
    fn assess(&self, path: &Arc<Path>) -> Verdict {
        let content = OpenerFileKind::read_header(path)
            .ok()
            .map(|h| OpenerFileKind::detect_content(&h));
        let name = OpenerFileKind::detect_by_extension(path);
        Verdict::evaluate(content.as_ref(), &name, path)
    }

    /// Ejecuta directamente un archivo binario o script tras confirmar si es ejecutable
    ///
    /// # Errores:
    ///
    /// Devuelve [`OpenerError::NoAppFound`] si la cabecera del archivo
    /// no corresponde a un ejecutable directo, o [`OpenerError::Io`] si no se puede leer o lanzar el proceso
    fn execute_confirmed(&self, path: &Arc<Path>) -> OpenerResult<()> {
        let header = OpenerFileKind::read_header(path)?;
        if !OpenerFileKind::detect_content(&header).is_directly_executable() {
            return Err(OpenerError::NoAppFound);
        }
        self.launch_executable_direct(path.clone())
    }

    /// Abre un archivo no ejecutable con su aplicación predeterminada o mediante
    /// `xdg-open`
    ///
    /// Rechaza ejecutables directos (binarios o scripts) para forzar que pasen por
    /// [`Self::execute_confirmed`]. Si no hay aplicación predeterminada
    /// registrada en XDG, delega el lanzamiento a `xdg-open`
    ///
    /// # Errores:
    ///
    /// Devuelve [`OpenerError::NoAppFound`] si el archivo es un ejecutable directo,
    /// o [`OpenerError::Io`] si falla la lectura de cabecera o el lanzamiento del proceso
    fn open_file(&self, path: Arc<Path>) -> OpenerResult<()> {
        let header = OpenerFileKind::read_header(&path)?;
        if OpenerFileKind::detect_content(&header).is_directly_executable() {
            return Err(OpenerError::NoAppFound);
        }

        let mime = self.resolve_mime(path.clone());

        if let Some(app) = self.resolve_default_app(&mime) {
            return self.launch_app(&app, path);
        }

        let mut cmd = Command::new("xdg-open");
        cmd.arg(&*path);
        Self::spawn_detached(&mut cmd, &path, "'xdg-open' ha fallado")?;
        Ok(())
    }

    /// Abre `path` utilizando la aplicación `.desktop` identificada por `app_id`
    ///
    /// # Errores
    ///
    /// Devuelve [`OpenerError::NoAppFound`] si `app_id` no
    /// está registrado en [`Self::apps`], o errores
    /// de análisis, ejecución derivados de [`Self::launch_app`]
    fn open_with(&self, app_id: &str, path: Arc<Path>) -> OpenerResult<()> {
        let app = self.apps.get(app_id).ok_or(OpenerError::NoAppFound)?;

        self.launch_app(app, path)
    }

    /// Devuelve la aplicación configurada como predeterminada para el tipo de MIME
    /// de `path` marcada con `is_default = true` o `None` si no hay ninguna asignada
    /// o ha sifo excluida
    fn get_default_app(&self, path: Arc<Path>) -> OpenerResult<Option<AppInfo>> {
        let mime = self.resolve_mime(path);
        Ok(self.resolve_default_app(&mime).map(|app| {
            let mut info: AppInfo = (app.as_ref()).into();
            info.is_default = true;
            info
        }))
    }

    /// Devuelve las aplicaciones compatibles con el tipo MIME de `path` ordenadas por relevancia
    ///
    /// El orden resultante sigue tres niveles:
    /// 1. Aplicación predeterminada del sistema (`is_default = true`, `is_recommended = true`)
    /// 2. Asociaciones explícitas en `[Added Associations]` de `mimeapps.list`
    /// 3. Resto de aplicaciones que declaran el tipo MIME en su archivo `.desktop` ordenadas alfabéticamente
    ///
    /// Excluye duplicados y entradas presentes en `[Removed Associations]`
    fn get_available_apps(&self, path: Arc<Path>) -> OpenerResult<Vec<AppInfo>> {
        let mime = self.resolve_mime(path);
        let default_app = self.resolve_default_app(&mime);

        let mut result: Vec<AppInfo> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();

        if let Some(app) = default_app
            && !self.is_removed(&mime, &app.id)
        {
            let mut info = app.to_app_info(true);
            info.is_default = true;
            info.is_recommended = true;
            seen.insert(app.id.clone());
            result.push(info);
        }

        if let Some(ids) = self.mime_associations.get(&mime) {
            for id in ids {
                if seen.contains(id) || self.is_removed(&mime, id) {
                    continue;
                }
                if let Some(app) = self.apps.get(id) {
                    let mut info = AppInfo::from(app.as_ref());
                    info.is_recommended = true;
                    seen.insert(id.clone());
                    result.push(info);
                }
            }
        }

        let mut others: Vec<AppInfo> = self
            .apps
            .values()
            .filter(|app| {
                !seen.contains(&app.id)
                    && app.mimes.contains(&mime)
                    && !self.is_removed(&mime, &app.id)
            })
            .map(|app| {
                let mut info = AppInfo::from(app.as_ref());
                info.is_recommended = true;
                info
            })
            .collect();

        others.sort_by_key(|a| a.name.to_lowercase());
        result.extend(others);

        Ok(result)
    }

    /// Devuelve todas las aplicaciones `.desktop` cargadas colocando primero las recomendadas
    /// para `path` (según [`Self::get_available_apps`]) y después el resto sin orden garantizado
    fn get_all_apps(&self, path: Arc<Path>) -> OpenerResult<Vec<AppInfo>> {
        // Primero las recomendadas
        let recommended_apps = self.get_available_apps(path)?;
        let recommended_ids: HashSet<_> = recommended_apps.iter().map(|r| &r.id).collect();

        let others: Vec<AppInfo> = self
            .apps
            .values()
            .filter(|app| !recommended_ids.contains(&app.id))
            .map(|app| app.to_app_info(false))
            .collect();

        let mut all_apps = recommended_apps;
        all_apps.extend(others);

        Ok(all_apps)
    }

    /// Establece `app_id` como aplicación predeterminada del sistema mediante `xdg-mime` para el
    /// tipo MIME de `path` y recarga los archivos `mimeapps.list` en memoria
    ///
    /// # Errores:
    ///
    /// Devuelve [`OpenerError::XDGMimeError`] si el comando `xdg-mime` no puede ejecutarse o
    /// finaliza con un código de salida distinto de cero
    fn set_system_default(&mut self, path: Arc<Path>, app_id: &str) -> OpenerResult<()> {
        let mime = self.resolve_mime(path);

        let status = Command::new("xdg-mime")
            .args(["default", app_id, &mime])
            .status()
            .map_err(|_| OpenerError::XDGMimeError)?;

        if !status.success() {
            return Err(OpenerError::XDGMimeError);
        }

        let (defaults, associations, removed) = Self::load_mimeapps(&self.apps);
        self.mime_defaults = defaults;
        self.mime_associations = associations;
        self.mime_removed = removed;

        Ok(())
    }

    fn has_app(&self, app_id: &str) -> bool {
        self.apps.contains_key(app_id)
    }

    fn get_app_by_id(&self, app_id: &str) -> Option<AppInfo> {
        self.apps.get(app_id).map(|app| app.to_app_info(false))
    }

    fn is_app_removed(&self, mime: &str, app_id: &str) -> bool {
        self.is_removed(mime, app_id)
    }
}

type HmSVS = HashMap<String, Vec<String>>;
type HmSS = HashMap<String, String>;

impl LinuxOpener {
    /// Inicializa el gestor escaneando las aplicaciones `.desktop` disponibles y cargando
    /// las asociaciones MIME configuradas según la especificación XDG
    pub fn init() -> Self {
        let apps = Self::load_all_apps();
        let (mime_defaults, mime_associations, mime_removed) = Self::load_mimeapps(&apps);
        Self {
            apps,
            mime_defaults,
            mime_associations,
            mime_removed,
            mime_cache: Mutex::new(LruCache::new(MIME_CACHE_LIMIT)),
        }
    }

    fn is_removed(&self, mime: &str, app_id: &str) -> bool {
        self.mime_removed
            .get(mime)
            .is_some_and(|ids| ids.iter().any(|id| id == app_id))
    }

    /// Carga aplicaciones por defecto, asociaciones añadidas y eliminadas desde las rutas XDG
    ///
    /// Las rutas se procesan de menor a mayor precedencia, por lo que las entradas posteriores
    /// sobrescriben las anteriores en `defaults` y `associations`
    fn load_mimeapps(apps: &HashMap<String, Arc<DesktopApp>>) -> (HmSS, HmSVS, HmSVS) {
        let mut defaults: HmSS = HashMap::new();
        let mut associations: HmSVS = HashMap::new();
        let mut removed: HmSVS = HashMap::new();

        for path in Self::mimeapps_list_paths() {
            Self::parse_mimeapps_file(&path, &mut defaults, &mut associations, &mut removed, apps);
        }

        (defaults, associations, removed)
    }

    /// Devuelve las rutas existentes de `mimeapps.list` ordenadas de menor a mayor precedencia
    /// (datos de sistema / configuración global / configuración de usuario)
    fn mimeapps_list_paths() -> Vec<PathBuf> {
        let mut paths = Vec::new();

        let xdg_data_dirs =
            std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
        for dir in xdg_data_dirs.split(':') {
            paths.push(PathBuf::from(dir).join("applications/mimeapps.list"));
        }

        let xdg_config_dirs =
            std::env::var("XDG_CONFIG_DIRS").unwrap_or_else(|_| "/etc/xdg".into());
        for dir in xdg_config_dirs.split(':') {
            paths.push(PathBuf::from(dir).join("mimeapps.list"));
        }

        let xdg_config_home = std::env::var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config")
            });

        paths.push(xdg_config_home.join("mimeapps.list"));

        paths.into_iter().filter(|p| p.exists()).collect()
    }

    /// Parsea un archivo `mimeapps.list` filtrando los identificadores que no existan en `apps`
    fn parse_mimeapps_file(
        path: &Path,
        defaults: &mut HmSS,
        associations: &mut HmSVS,
        removed: &mut HmSVS,
        apps: &HashMap<String, Arc<DesktopApp>>,
    ) {
        let Ok(content) = std::fs::read_to_string(path) else {
            return;
        };

        #[derive(PartialEq)]
        enum Section {
            Default,
            Added,
            Removed,
            Other,
        }
        let mut section = Section::Other;

        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }

            match line {
                "[Default Applications]" => {
                    section = Section::Default;
                    continue;
                }
                "[Added Associations]" => {
                    section = Section::Added;
                    continue;
                }
                "[Removed Associations]" => {
                    section = Section::Removed;
                    continue;
                }
                s if s.starts_with("[") => {
                    section = Section::Other;
                    continue;
                }
                _ => {}
            }

            if section == Section::Other {
                continue;
            }

            let Some((mime, value)) = line.split_once("=") else {
                continue;
            };
            let mime = mime.trim().to_string();

            // descarta las aplicaciones no instaladas o ignoradas (como las marcadas con «NoDisplay=true»)
            let valid_ids: Vec<String> = value
                .split(';')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .filter(|id| apps.contains_key(*id))
                .map(|s| s.to_string())
                .collect();

            if valid_ids.is_empty() {
                continue;
            }

            match section {
                Section::Default => {
                    // según XDG, la primera aplicación válida de la lista define la predeterminada
                    defaults.insert(mime, valid_ids[0].clone());
                }
                Section::Added => {
                    associations.insert(mime, valid_ids);
                }
                Section::Removed => {
                    removed.entry(mime).or_default().extend(valid_ids);
                }
                Section::Other => {}
            }
        }
    }

    fn load_all_apps() -> HashMap<String, Arc<DesktopApp>> {
        Self::load_apps_from(&Self::app_dirs())
    }

    /// Escanea los directorios indicados en orden y registra archivos `.desktop` válidos
    ///
    /// Conserva la primera aparición de cada identificador (`app.id`) permitiendo que
    /// los directorios de usuario prevalezcan sobre los del sistema
    fn load_apps_from(dirs: &[PathBuf]) -> HashMap<String, Arc<DesktopApp>> {
        let mut apps = HashMap::new();

        for dir in dirs {
            let Ok(entries) = std::fs::read_dir(dir) else {
                continue;
            };

            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().is_some_and(|e| e == "desktop")
                    && let Some(app) = Self::parse_desktop_file(&path)
                {
                    apps.entry(app.id.clone()).or_insert_with(|| Arc::new(app));
                }
            }
        }

        apps
    }

    /// Devuelve los directorios existentes donde buscar archivos `.desktop`
    /// ordenados de mayor a menor prioridad (los de usuario y flatpak local van antes que los de sistema)
    fn app_dirs() -> Vec<PathBuf> {
        let mut dirs = vec![];

        let home = KnownDirsManager::get().home.to_owned();

        dirs.push(home.join(".local/share/applications"));
        dirs.push(home.join(".local/share/flatpak/exports/share/applications"));

        let xdf_data_dirs =
            std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());

        for d in xdf_data_dirs.split(":") {
            dirs.push(PathBuf::from(d).join("applications"));
            dirs.push(PathBuf::from(d).join("flatpak/exports/share/applications"));
        }

        dirs.into_iter().filter(|p| p.is_dir()).collect()
    }

    fn parse_desktop_file(path: &Path) -> Option<DesktopApp> {
        let content = std::fs::read_to_string(path).ok()?;
        let id = path.file_name()?.to_str()?.to_string();

        let (name, exec, icon, mimes) = Self::extract_desktop_fields(&content)?;

        Some(DesktopApp {
            id,
            name,
            exec,
            icon,
            mimes: mimes.into_iter().collect(),
        })
    }

    /// Extrae los campos relevantes de la sección `[Desktop Entry]` de un archivo `.desktop`
    ///
    /// Devuelve `None` si la entrada tiene `NoDisplay=true` o si carece de nombre o comando `Exec`
    ///
    /// Resuelve el nombre localizado comparando primero el código completo de idioma (ejemplo `es_ES`) y luego el prefijo base (ejemplo `es`)
    fn extract_desktop_fields(
        content: &str,
    ) -> Option<(String, String, Option<String>, Vec<String>)> {
        let mut in_desktop_entry = false;
        let mut name: Option<String> = None;
        let mut localized_names: HashMap<String, String> = HashMap::new();
        let mut exec: Option<String> = None;
        let mut icon: Option<String> = None;
        let mut mimes: Vec<String> = Vec::new();
        let mut no_display = false;

        let sys_lang = std::env::var("LANG")
            .or_else(|_| std::env::var("LC_ALL"))
            .or_else(|_| std::env::var("LC_MESSAGES"))
            .unwrap_or_default();
        let lang_code = sys_lang.split('.').next().unwrap_or("");
        let lang_prefix = lang_code.split('_').next().unwrap_or("");

        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with("#") {
                continue;
            }

            if line.starts_with('[') && line.ends_with(']') {
                in_desktop_entry = line == "[Desktop Entry]";
                continue;
            }

            if !in_desktop_entry {
                continue;
            }

            if let Some(v) = line.strip_prefix("NoDisplay=") {
                no_display = v.trim().eq_ignore_ascii_case("true");
            }
            if let Some(v) = line.strip_prefix("Name=") {
                name = Some(v.trim().to_string());
            } else if line.starts_with("Name[") {
                if let Some(rest) = line.strip_prefix("Name[")
                    && let Some((lang, val)) = rest.split_once(']')
                {
                    let val = val.strip_prefix('=').unwrap_or(val).trim();
                    localized_names.insert(lang.to_string(), val.trim().to_string());
                }
            } else if let Some(v) = line.strip_prefix("Exec=") {
                exec = Some(v.trim().to_string());
            } else if let Some(v) = line.strip_prefix("Icon=") {
                icon = Some(v.trim().to_string());
            } else if let Some(v) = line.strip_prefix("MimeType=") {
                mimes = v
                    .split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string())
                    .collect();
            }
        }

        if no_display {
            return None;
        }

        let final_name = localized_names
            .get(lang_code)
            .or_else(|| localized_names.get(lang_prefix))
            .or(name.as_ref())
            .cloned()?;

        Some((final_name, exec?, icon, mimes))
    }

    /// Resuelve el tipo MIME de un archivo mediante `xdg-mime` usando
    /// la caché LRU interna guardada por ruta, fecha de modificación y tamaño
    ///
    /// Si la ejecución de `xdg-mime` falla, devuelve `"application/octet-stream"`
    pub fn resolve_mime(&self, path: Arc<Path>) -> String {
        let key = MimeCacheKey::try_from_path(path.clone());
        if let Some(ref k) = key
            && let Some(cached) = self.mime_cache.lock().get(k).cloned()
        {
            return cached;
        }

        let mime = Command::new("xdg-mime")
            .args(["query", "filetype", &path.to_string_lossy()])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_else(|_| "application/octet-stream".into());

        if let Some(k) = key {
            self.mime_cache.lock().put(k, mime.clone());
        }
        mime
    }

    fn resolve_default_app(&self, mime: &str) -> Option<Arc<DesktopApp>> {
        let id = self.mime_defaults.get(mime)?;
        if self.is_removed(mime, id) {
            return None;
        }
        self.apps.get(id).cloned()
    }

    /// Selecciona un subconjunto reducido de variables de entorno
    /// de sesión para ejecutar binarios directos sin heredar todo el entorno del proceso padre
    fn minimal_env(&self) -> Vec<(&'static str, String)> {
        let mut env = vec![];
        for key in &[
            "HOME",
            "USER",
            "LOGNAME",
            "SHELL",
            "PATH",
            "XDG_RUNTIME_DIR",
            "DISPLAY",
            "WAYLAND_DISPLAY",
            "DBUS_SESSION_BUS_ADDRESS",
            "LANG",
            "LC_ALL",
        ] {
            if let Ok(val) = std::env::var(key) {
                env.push((*key, val));
            }
        }
        env
    }

    /// Lanza un comando desacoplado de la entrada o salida estándar y de su grupo de procesos
    ///
    /// Crea un hilo secundario para esperar la finalización del proceso hijo y evitar procesos zombis, registrando el estado de salida mediante macros de tracing
    ///
    /// # Errores:
    ///
    /// Devuelve [`OpenerError::Io`] si el sistema operativo no puede crear el proceso hijo
    fn spawn_detached(cmd: &mut Command, path: &Path, msg: &str) -> OpenerResult<u32> {
        let mut child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map_err(|e| OpenerError::Io {
                path: path.into(),
                msg: msg.into(),
                source: e,
            })?;

        let pid = child.id();

        std::thread::spawn(move || match child.wait() {
            Ok(s) if !s.success() => {
                warn!("Ha terminado con: {s}");
            }
            Ok(s) => {
                debug!("Se ha salido con: {s}");
            }
            Err(e) => {
                error!("Ha ocurrido un error: {e}");
            }
        });

        Ok(pid)
    }

    /// Ejecuta directamente un binario o script en
    /// su propio directorio padre con entorno mínimo
    ///
    /// Si el archivo tiene extensión `.AppImage` o `.appimage`,
    /// intenta asignarle permisos de ejecución (`chmod +x`) antes de lanzarlo
    ///
    /// # Errores:
    ///
    /// Devuelve [`OpenerError::Io`] si no se pueden leer los metadatos,
    /// falla la ejecución de`chmod` o no es posible iniciar el proceso
    fn launch_executable_direct(&self, path: Arc<Path>) -> OpenerResult<()> {
        debug!("Ingrasa a direct");
        use std::os::unix::fs::PermissionsExt;
        let metadata = std::fs::metadata(&path).map_err(|e| OpenerError::Io {
            msg: "No se puede leer metadata".into(),
            path: path.clone(),
            source: e,
        })?;

        let permissions = metadata.permissions();
        if permissions.mode() & 0o111 == 0 {
            warn!("El archivo no tiene permisos de ejecución. Intentando dar permisos.");
        }

        if path.extension().and_then(|e| e.to_str()) == Some("AppImage")
            || path.extension().and_then(|e| e.to_str()) == Some("appimage")
        {
            match Command::new("chmod")
                .args(["+x", &path.to_string_lossy()])
                .status()
            {
                Ok(e) if e.success() => {
                    debug!("Se han dado permisos.");
                }
                Ok(e) => {
                    debug!("Ha salido con: {:?}", e.code());
                }
                Err(e) => {
                    return Err(OpenerError::Io {
                        path,
                        msg: "Ha ocurrido un error al dar permisos".into(),
                        source: e,
                    });
                }
            }
        }

        let mut cmd = Command::new(path.to_path_buf());
        cmd.current_dir(path.parent().unwrap_or(Path::new("")))
            .env_clear()
            .envs(self.minimal_env());
        Self::spawn_detached(&mut cmd, &path, "No se ha podido lanzar")?;
        Ok(())
    }

    /// Lanza una aplicación `.desktop` pasando `path` como argumento
    ///
    /// Prioriza `gtk-launch` si está disponible en `PATH`.
    /// En caso contrario, analiza el campo `Exec` manualmente y
    /// bloquea intérpretes o comandos de elevación de privilegios
    ///
    /// # Errores
    ///
    /// Devuelve [`OpenerError::ArgsEmpty`] si `Exec` no produce
    /// argumentos válidos, [`OpenerError::BlockedExecutable`]
    /// si el binario principal está en la lista de exclusión,
    /// o errores de análisis y I/O al construir o lanzar el proceso
    fn launch_app(&self, app: &DesktopApp, path: Arc<Path>) -> OpenerResult<()> {
        if which::which("gtk-launch").is_ok() {
            let mut cmd = Command::new("gtk-launch");
            cmd.arg(&app.id).arg(&*path);
            Self::spawn_detached(&mut cmd, &path, "'gtk-launch' ha fallado")?;
            return Ok(());
        }

        let args = Self::build_exec_args(&app.exec, path.clone())?;

        if args.is_empty() {
            return Err(OpenerError::ArgsEmpty);
        }

        let bin = Path::new(&args[0])
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("");

        const BLOCKED: &[&str] = &[
            "bash", "sh", "zsh", "fish", "dash", "ksh", "csh", "tcsh", "sudo", "su", "pkexec",
            "doas", "python", "python3", "python2", "ruby", "perl", "lua", "node", "php", "deno",
            "bun", "xterm", "xdg-open", "nohup", "setsid", "rm", "dd",
        ];

        if BLOCKED.contains(&bin) {
            return Err(OpenerError::BlockedExecutable { name: bin.into() });
        }

        let mut cmd = Command::new(&args[0]);
        cmd.args(&args[1..]);
        Self::spawn_detached(&mut cmd, &path, "No se ha podido lanzar la app")?;
        Ok(())
    }

    /// Expande los códigos de campo de la especificación
    /// Desktop Entry (`%f`, `%u`, etc) en una lista
    /// de argumentos lista para ejecutar
    ///
    /// Si la cadena `Exec` no incluye ningún marcador
    /// de archivo o URL, añade `path` al final
    ///
    /// # Errores:
    ///
    /// Devuelve [`OpenerError::ExecParseFailed`] si la cadena
    /// `Exec` contiene comillas o secuencias de escape
    /// inválidas según [`shell_words::split`]
    fn build_exec_args(exec: &str, path: Arc<Path>) -> OpenerResult<Vec<String>> {
        let path_str = path.to_string_lossy().to_string();
        let url_str = format!("file://{path_str}");
        let mut has_file_arg = false;

        let tokens =
            shell_words::split(exec).map_err(|e| OpenerError::ExecParseFailed { error: e })?;

        let mut args: Vec<String> = tokens
            .into_iter()
            .filter_map(|tok| match tok.as_str() {
                "%f" | "%F" => {
                    has_file_arg = true;
                    Some(path_str.clone())
                }
                "%u" | "%U" => {
                    has_file_arg = true;
                    Some(url_str.clone())
                }
                // códigos obsoletos o de metadatos que no aplican al lanzamiento directo
                "%d" | "%D" | "%n" | "%N" | "%v" | "%m" | "%i" | "%c" | "%k" => None,
                other => Some(other.replace("%%", "%")),
            })
            .collect();

        if !has_file_arg && !args.is_empty() {
            args.push(path_str);
        }

        Ok(args)
    }
}

#[cfg(test)]
mod test {
    use crate::core::system::fileopener_module::platform::linux::temp_dir::TempDir;

    use super::*;

    #[test]
    fn child_is_reaped() {
        // crear un nuevo comando
        let mut cmd = Command::new("true");
        // spawneando un proceso
        let pid = LinuxOpener::spawn_detached(&mut cmd, Path::new("/tmp"), "test").unwrap();

        std::thread::sleep(std::time::Duration::from_millis(300));

        assert!(!Path::new(&format!("/proc/{pid}")).exists());
    }

    #[test]
    fn child_stdio_is_null() {
        let mut cmd = Command::new("sleep");
        cmd.arg("1");
        let pid = LinuxOpener::spawn_detached(&mut cmd, Path::new("/tmp"), "test").unwrap();

        for fd in [0, 1, 2] {
            let target = std::fs::read_link(format!("/proc/{pid}/fd/{fd}")).unwrap();
            assert_eq!(target, Path::new("/dev/null"), "fd {fd}");
        }
    }

    #[test]
    fn child_gets_own_process_group() {
        let mut cmd = Command::new("sleep");
        cmd.arg("1");
        let pid = LinuxOpener::spawn_detached(&mut cmd, Path::new("/tmp"), "test").unwrap();

        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();

        // el campo «comm» va entre paréntesis y puede contener espacios así que buscamos el último «)»
        let after = &stat[stat.rfind(')').unwrap() + 2..];
        let pgrp: u32 = after.split_whitespace().nth(2).unwrap().parse().unwrap();
        assert_eq!(pgrp, pid);
    }

    #[test]
    fn user_app_overrides_sys_app() {
        // inicializar el manager de directorios
        KnownDirsManager::init();

        let user = TempDir::new("user");
        let system = TempDir::new("system");

        let content = |name: &str| format!("[Desktop Entry]\nName={name}\nExec=x\n");

        std::fs::write(user.path().join("foo.desktop"), content("Usuario")).unwrap();
        std::fs::write(system.path().join("foo.desktop"), content("Sistema")).unwrap();

        let apps =
            LinuxOpener::load_apps_from(&[user.path().to_path_buf(), system.path().to_path_buf()]);

        assert_eq!(apps["foo.desktop"].name, "Usuario");
    }

    #[test]
    fn open_file() {
        KnownDirsManager::init();
        let system = TempDir::new("system");
        let elf = system.path().join("binario");
        std::fs::write(&elf, b"\x7fELF\x02\x01\x00\x00\x00\x00\x00\x00").unwrap();

        let err = LinuxOpener::init()
            .open_file(elf.into())
            .expect_err("un ELF no debe abrirse con open_file");

        assert!(
            matches!(err, OpenerError::NoAppFound),
            "Esperaba NoAppFound, ha obtenido {err:?}"
        );
    }

    #[test]
    fn removed_default_is_not_used() {
        let app = DesktopApp {
            id: "foo.desktop".into(),
            name: "Foo".into(),
            exec: "foo".into(),
            icon: None,
            mimes: HashSet::new(),
        };

        let mut apps = HashMap::new();
        apps.insert(app.id.clone(), Arc::new(app));

        let mut defaults = HashMap::new();
        defaults.insert("text/plain".to_string(), "foo.desktop".to_string());

        let mut removed = HashMap::new();
        removed.insert("text/plain".to_string(), vec!["foo.desktop".to_string()]);

        let opener = LinuxOpener {
            apps,
            mime_defaults: defaults,
            mime_associations: HashMap::new(),
            mime_removed: removed,
            mime_cache: Mutex::new(LruCache::new(MIME_CACHE_LIMIT)),
        };

        assert!(opener.resolve_default_app("text/plain").is_none());
    }
}
