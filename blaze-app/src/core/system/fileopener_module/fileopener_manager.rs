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

use crate::core::system::fileopener_module::error::{OpenerError, OpenerResult};
use crate::core::system::fileopener_module::platform::linux::structs::OpenerFileKind;
use crate::core::system::fileopener_module::platform::opener_trait::AppInfo;
use crate::core::system::fileopener_module::platform::risk::OpenIntent;
use crate::core::system::fileopener_module::platform::{FileOpener, PlatformOpener};
use directories::ProjectDirs;
use once_cell::sync::Lazy;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::{path::Path, sync::Arc};
use tracing::warn;

/// Asociaciones MIME persistidas localmente por Blaze
#[derive(Debug, Default, Serialize, Deserialize)]
struct LocalAssociations {
    #[serde(default)]
    associations: HashMap<String, String>,
}

impl LocalAssociations {
    /// Carga las asociaciones desde `path`
    ///
    /// Si el archivo no existe, devuelve una instancia vacía. Si el contenido
    /// del toml está corrupto intena renombrarlo con extensión `«.bak»` para
    /// conservarlo antes de volver el valor al por defecto
    fn load(path: &Path) -> Self {
        let Ok(content) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        match toml::from_str(&content) {
            Ok(v) => v,
            Err(e) => {
                warn!("El toml está corrupto. Usando default: {e}");
                let backup = path.with_extension("toml.bak");
                if let Err(err) = std::fs::rename(path, &backup) {
                    warn!(
                        "No se ha podido guardar la copia de seguridad {}: {err}",
                        backup.display()
                    );
                }
                Default::default()
            }
        }
    }

    /// Persiste las asociaciones en `path` mediante escritura
    /// atómica (directorio tempora, sync all, renombrado)
    ///
    /// # Errores:
    ///
    /// Devuelve [`OpenerError::TomlError`] si falla la serialización
    /// o [`OpenerError::Io`] si falla alguna operación de escritura,
    /// sincronización o renombrado del documento, limpiando el archivo
    /// temporal
    fn save(&self, path: &Path) -> OpenerResult<()> {
        let content = toml::to_string_pretty(self).map_err(|e| OpenerError::TomlError {
            path: path.into(),
            msg: "Serialización TOML ha fallado".into(),
            source: e,
        })?;

        let temp_path = path.with_extension("tmp");
        let write_result = (|| -> std::io::Result<()> {
            let mut file = std::fs::File::create(&temp_path)?;
            std::io::Write::write_all(&mut file, content.as_bytes())?;
            file.sync_all()?;
            std::fs::rename(&temp_path, path)?;
            Ok(())
        })();

        if let Err(e) = write_result {
            let _ = std::fs::remove_file(&temp_path);
            return Err(OpenerError::Io {
                path: path.into(),
                msg: "Ha fallado la escritura atómica".into(),
                source: e,
            });
        }

        Ok(())
    }
}

/// Instancia global lazy del gestor de apertura de archivos
pub static GLOBAL_FILE_OPENER: Lazy<Arc<RwLock<FileOpenerManager>>> =
    Lazy::new(|| Arc::new(RwLock::new(FileOpenerManager::init())));

/// Coordina la apertura de archivos combinando las perferencias locales de Blaze
/// con el gestor nativo de la plataforma ([`PlatformOpener`])
///
/// Las asociaciones locales tienen prioridad sobre las configuraciones del
/// sistema operativo siempre que la aplicación siga instalada y no esté
/// marcada como eliminada
pub struct FileOpenerManager {
    opener: PlatformOpener,
    local: RwLock<LocalAssociations>,
    /// Ruta del archivo `mime_associations.toml` o `None` si
    /// el entorno no expone directorio de configuración (en este caso, los datos persistirán en memoria)
    local_path: Option<Arc<Path>>,
}

impl FileOpenerManager {
    /// Inicializa el gestor cargando las asociaciones locales
    /// desde la ruta de configuración del usuario resuelta
    /// por [`Self::with_local_path`]
    fn init() -> Self {
        Self::with_local_path(Self::resolve_config_path())
    }

    /// Crea una instancia usando `local_path` como respaldo en disco para
    /// las asociaciones MIME
    ///
    /// Si `local_path` es `None` o el archivo aún no existe,
    /// entonces arranca desde un mapa vacío sin crear ningún
    /// archivo en disco hasta que se modifique una sociación
    fn with_local_path(local_path: Option<Arc<Path>>) -> Self {
        let local = local_path
            .as_deref()
            .map_or_else(LocalAssociations::default, LocalAssociations::load);
        Self {
            opener: PlatformOpener::init(),
            local: RwLock::new(local),
            local_path,
        }
    }

    /// Resuelve y crea si es necesario la ruta `mime_associations.toml`
    /// en el directorio de configuración del usuario devolviendo `None`
    /// si no es accesible
    fn resolve_config_path() -> Option<Arc<Path>> {
        let dirs = match ProjectDirs::from("com", "blazepilot", "blazepilotapp") {
            Some(p) => p,
            None => {
                warn!("ProjectDirs no disponible. Las asociaciones MIME no persistirán en disco");
                return None;
            }
        };
        let dir = dirs.config_dir();
        if let Err(e) = std::fs::create_dir_all(dir) {
            warn!(
                "No se ha podido crear el directorio de configuración: {}: {e}",
                dir.display()
            );
            return None;
        }

        Some(dir.join("mime_associations.toml").into())
    }

    /// Abre `path` respetando la intención del usuario (`intent`),
    /// las comprobaciones de riesgo y la prioridad de asociaciones
    /// locacles sobre las del sistema
    ///
    /// # Errores:
    ///
    /// Devuelve [`OpenerError::NeedsConfirmation`] si `intent`
    /// no es [`OpenIntent::Execute`] y el archivo requiere confirmación previa
    /// según [`FileOpener::assess`]. [`OpenerError::NoAppFound`] si existe una
    /// asociación local aplicable pero el archivo resulta ser un ejecutable
    /// directo (que debe lanzarse con [`OpenIntent::Execute`]). También, errores
    /// de I/O o lanzamiento propagados desde [`PlatformOpener`]
    pub fn open_file(&self, path: Arc<Path>, intent: OpenIntent) -> OpenerResult<()> {
        match intent {
            OpenIntent::Ask => {
                let verdict = self.opener.assess(&path);
                tracing::debug!(?verdict, "open_file: assess");
                if verdict.needs_confirmation() {
                    return Err(OpenerError::NeedsConfirmation { path, verdict });
                }
            }
            OpenIntent::Execute => {
                return self.opener.execute_confirmed(&path);
            }
            OpenIntent::OpenNormal => {
                let verdict = self.opener.assess(&path);
                if verdict.needs_confirmation() {
                    return Err(OpenerError::NeedsConfirmation { path, verdict });
                }
            }
        }

        let mime = self.opener.get_mime(path.clone());

        if let Some(app_id) = self.local.read().associations.get(&mime).cloned() {
            let usable =
                self.opener.has_app(&app_id) && !self.opener.is_app_removed(&mime, &app_id);

            if usable {
                // revalida la cabecera antes de lanzar por si el archivo cambión tras `assess`
                let header = OpenerFileKind::read_header(&path)?;
                if OpenerFileKind::detect_content(&header).is_directly_executable() {
                    return Err(OpenerError::NoAppFound);
                }
                return self.opener.open_with(&app_id, path);
            }

            warn!("La asociación local {app_id} para {mime} ya no es usable; usando el sistema");
        }

        self.opener.open_file(path)
    }

    /// Abre `path` directamente con la aplicación identificada por `app_id`
    pub fn open_with(&self, app_id: &str, path: Arc<Path>) -> OpenerResult<()> {
        self.opener.open_with(app_id, path)
    }

    /// Devuelve la aplicación predeterminada efectiva para `path`, priorizando
    /// la asociación local de Blaze si sigue siendo válida y delegando al sistema
    /// en caso contrario
    pub fn get_default_app(&self, path: Arc<Path>) -> OpenerResult<Option<AppInfo>> {
        let mime = self.opener.get_mime(path.clone());

        if let Some(app_id) = self.local.read().associations.get(&mime).cloned() {
            let usable =
                self.opener.has_app(&app_id) && !self.opener.is_app_removed(&mime, &app_id);

            if usable && let Some(mut info) = self.opener.get_app_by_id(&app_id) {
                info.is_default = true;
                return Ok(Some(info));
            }

            warn!("La asociación local {app_id} para {mime} ya no es usable; usando el sistema");
        }

        self.opener.get_default_app(path)
    }

    /// Devuelve todas las aplicaciones del sistema con las marcas `is_default`
    /// ajustadas según la asociación local vigente para ese `path`
    pub fn get_all_apps(&self, path: Arc<Path>) -> OpenerResult<Vec<AppInfo>> {
        let mime = self.opener.get_mime(path.clone());
        let mut apps = self.opener.get_all_apps(path)?;
        self.apply_local_default(&mime, &mut apps);
        Ok(apps)
    }

    /// Devuelve el identificador guardado localmente por Blaze para el tipo
    /// MIME de `path` sin consultar la configuración del sistema operativo
    ///
    /// Permite a la interfaz determinar si debe ofrecer la opción de quitar
    /// el predeterminado local
    pub fn get_local_default_id(&self, path: Arc<Path>) -> Option<String> {
        let mime = self.opener.get_mime(path);
        self.local.read().associations.get(&mime).cloned()
    }

    /// Sincroniza la lista `apps` con la preferencia local de `mime` y
    /// marca a la aplicación local como predeterminada y la inserta al inicio como
    /// recomendada si no estaba en el listado
    fn apply_local_default(&self, mime: &str, apps: &mut Vec<AppInfo>) {
        let Some(local_id) = self.local.read().associations.get(mime).cloned() else {
            return;
        };

        if !self.opener.has_app(&local_id) || self.opener.is_app_removed(mime, &local_id) {
            warn!("La asociación local {local_id} para {mime} ya no es usable");
            return;
        }

        if apps.iter().any(|app| app.id == local_id) {
            for app in apps.iter_mut() {
                app.is_default = app.id == local_id;
            }
        } else if let Some(mut info) = self.opener.get_app_by_id(&local_id) {
            for app in apps.iter_mut() {
                app.is_default = false;
            }
            info.is_default = true;
            info.is_recommended = true;
            apps.insert(0, info);
        }
    }

    /// Establece `app_id` como aplicación predeterminada para el tipo de MIME
    /// de ese `path` en Blaze y si `save_to_system` es `true`, también en el
    /// sistema operativo
    ///
    /// Si falla el guardado o la actualización en el sistema, revierte el estado
    /// en memoria (y en el archivo local si ya estaba escrito) al valor anterior
    ///
    /// # Errores:
    ///
    /// Devuelve [`OpenerError::NoAppFound`] si `app_id` no existe o ha sido excluida
    /// para ese tipo de MIME. También, errores de serialización, I/O o [`OpenerError::XDGMimeError`] si falla la persistencia, tras ejecutar la reversión correspondiente
    pub fn set_default_app(
        &mut self,
        path: Arc<Path>,
        app_id: &str,
        save_to_system: bool,
    ) -> OpenerResult<()> {
        let mime = self.opener.get_mime(path.clone());
        if !self.opener.has_app(app_id) || self.opener.is_app_removed(&mime, app_id) {
            return Err(OpenerError::NoAppFound);
        }

        let prev = {
            let mut local = self.local.write();
            let prev = local.associations.insert(mime.clone(), app_id.to_string());

            if let Some(local_path) = self.local_path.as_deref()
                && let Err(e) = local.save(local_path)
            {
                match prev {
                    Some(v) => local.associations.insert(mime.clone(), v),
                    None => local.associations.remove(&mime),
                };
                return Err(e);
            }
            prev
        };

        // si el sistema rechaza el cambio, deshace tanto el mapa en memoria como el archivo toml
        if save_to_system && let Err(e) = self.opener.set_system_default(path, app_id) {
            let mut local = self.local.write();
            match prev {
                Some(v) => local.associations.insert(mime.clone(), v),
                None => local.associations.remove(&mime),
            };

            if let Some(local_path) = self.local_path.as_deref()
                && let Err(save_err) = local.save(local_path)
            {
                warn!("No se ha podido revertir el TOML por fallo del sistema: {save_err}");
            }

            return Err(e);
        }

        Ok(())
    }

    /// Elimina la asociación local guardada por Blaze para el tipo MIME de `path`
    ///
    /// Si falla la escritura en disco, restaura la entrada eliminada en memoria
    ///
    /// # Errores:
    ///
    /// Devuelve el error de serialización o I/O de [`LocalAssociations::save`] si
    /// no puede actualizar el archivo de configuración
    pub fn clear_local_default(&self, path: Arc<Path>) -> OpenerResult<()> {
        let mime = self.opener.get_mime(path);
        let mut local = self.local.write();
        let removed = local.associations.remove(&mime);

        if let Some(local_path) = self.local_path.as_deref()
            && let Err(e) = local.save(local_path)
        {
            if let Some(v) = removed {
                local.associations.insert(mime, v);
            }
            return Err(e);
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::system::fileopener_module::platform::{FileOpener, linux::temp_dir::TempDir};

    fn first_app_id(manager: &FileOpenerManager, file: &Arc<Path>) -> Option<String> {
        manager
            .opener
            .get_all_apps(file.clone())
            .ok()?
            .into_iter()
            .next()
            .map(|app| app.id)
    }

    #[test]
    fn set_default_rejects_unknown_app_before_saving() {
        let dir = TempDir::new("test");
        let file = dir.sample_file(&dir);
        let toml = dir.path().join("mime_associations.toml");
        let mut manager = FileOpenerManager::with_local_path(Some(toml.clone().into()));

        let err = manager
            .set_default_app(file, "esta-app-no-existe.desktop", false)
            .unwrap_err();

        assert!(matches!(err, OpenerError::NoAppFound));
        assert!(
            !toml.exists(),
            "no debe crearse el TOML si la validación falla"
        );
    }

    #[test]
    fn set_and_clear_local_default() {
        let dir = TempDir::new("test");
        let file = dir.sample_file(&dir);
        let toml = dir.path().join("mime_associations.toml");
        let mut manager = FileOpenerManager::with_local_path(Some(toml.clone().into()));

        let Some(app_id) = first_app_id(&manager, &file) else {
            return;
        };

        manager
            .set_default_app(file.clone(), &app_id, false)
            .unwrap();

        assert_eq!(
            manager.get_local_default_id(file.clone()).as_deref(),
            Some(app_id.as_str())
        );
        assert!(std::fs::read_to_string(&toml).unwrap().contains(&app_id));

        manager.clear_local_default(file.clone()).unwrap();

        assert_eq!(manager.get_local_default_id(file), None);
        assert!(!std::fs::read_to_string(&toml).unwrap().contains(&app_id));
    }

    #[test]
    fn set_default_rolls_back_memory_if_save_fails() {
        let dir = TempDir::new("test");
        let file = dir.sample_file(&dir);
        let bad_path = dir.path().join("no_existe").join("mime_associations.toml");
        let mut manager = FileOpenerManager::with_local_path(Some(bad_path.into()));

        let Some(app_id) = first_app_id(&manager, &file) else {
            return;
        };
        let mime = manager.opener.get_mime(file.clone());

        assert!(manager.set_default_app(file, &app_id, false).is_err());
        assert!(
            !manager.local.read().associations.contains_key(&mime),
            "la asociación en memoria debe revertirse si falla el guardado"
        );
    }

    #[test]
    fn corrupt_toml_is_backed_up() {
        let dir = TempDir::new("test");
        let toml = dir.path().join("mime_associations.toml");
        std::fs::write(&toml, "esto no es toml [[[").unwrap();

        let local = LocalAssociations::load(&toml);

        assert!(local.associations.is_empty());
        assert!(!toml.exists(), "el original se renombra");
        assert!(
            toml.with_extension("toml.bak").exists(),
            "debe quedar una copia de seguridad"
        );
    }
}
