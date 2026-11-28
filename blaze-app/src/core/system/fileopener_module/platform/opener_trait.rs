use crate::core::system::fileopener_module::{error::OpenerResult, platform::risk::Verdict};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// Origen del icono asociado a una aplicación detectada en el sistema
#[derive(Debug, Clone)]
pub enum AppIconSource {
    /// Nombre lógico o identificador de tema pendiente de resolver a una ruta en disco
    Unresolved(String),
    /// Ruta absoluta al archivo de imagen o SVG del icono ya localizado
    Path(PathBuf),
    /// La aplicación no declara icono o no se encontró ninguno válido
    None,
}

/// Metadatos públicos de una aplicación disponible para abrir archivos
#[derive(Debug, Clone)]
pub struct AppInfo {
    /// Identificador único de la aplicación
    pub id: String,
    /// Nombre legible para mostrar en la interfaz
    pub name: String,
    /// Estado de resolución del icono de la aplicación
    pub icon: AppIconSource,
    /// Indica si es la aplicación predeterminada para el archivo o tipo MIME consultado
    pub is_default: bool,
    /// Indica si la aplicación está recomendada para el archivo consultado
    pub is_recommended: bool,
}

/// Contrato multiplataforma para inspeccionar, asociar y abrir archivos con aplicaciones del sistema
pub trait FileOpener: Send + Sync {
    /// Resuelve y devuelve el tipo MIME del archivo indicado
    fn get_mime(&self, path: Arc<Path>) -> String;

    /// Evalúa la seguridad y coherencia entre el contenido real y la extensión de `path`
    fn assess(&self, path: &Arc<Path>) -> Verdict;

    /// Ejecuta directamente un archivo ejecutable tras haber sido
    /// confirmado de manera explícita
    fn execute_confirmed(&self, path: &Arc<Path>) -> OpenerResult<()>;

    /// Abre `path` con la aplicación predeterminada configurada en el sistema
    fn open_file(&self, path: Arc<Path>) -> OpenerResult<()>;

    /// Abre `path` utilizando la aplicación identificada por `app_id`
    fn open_with(&self, app_id: &str, path: Arc<Path>) -> OpenerResult<()>;

    /// Devuelve la aplicación predeterminada del sistema para `path` si existe
    fn get_default_app(&self, path: Arc<Path>) -> OpenerResult<Option<AppInfo>>;

    /// Devuelve la lista de aplicaciones recomendadas o compatibles para abrir `path`
    fn get_available_apps(&self, path: Arc<Path>) -> OpenerResult<Vec<AppInfo>>;

    /// Devuelve todas las aplicaciones registradas en el sistema priorizando las recomendadas para `path`
    fn get_all_apps(&self, path: Arc<Path>) -> OpenerResult<Vec<AppInfo>>;

    /// Registra `app_id` como la aplicación predeterminada del sistema para el tipo de `path`
    fn set_system_default(&mut self, path: Arc<Path>, app_id: &str) -> OpenerResult<()>;

    /// Comprueba si existe una aplicación registrada con el identificador `app_id`
    fn has_app(&self, app_id: &str) -> bool;

    /// Obtiene los metadatos de una aplicación por su identificador sin contexto de archivo
    fn get_app_by_id(&self, app_id: &str) -> Option<AppInfo>;

    /// Indica si `app_id` fue desvinculada explícitamente de `mime` en la configuración del sistema
    fn is_app_removed(&self, mime: &str, app_id: &str) -> bool;
}
