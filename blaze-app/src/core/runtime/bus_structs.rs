use crate::core::bootstrap::quick_access_manager::platform::structs::QuickLinks;
use crate::core::files::blaze_motor::motor_structs::FileEntry;
use crate::core::system::fileopener_module::platform::risk::{OpenIntent, Verdict};
use crate::core::system::updater::updater_manager::UpdateMessages;
use crate::ui::image_preview::image_preview_handler::ImagePreviewState;
use egui::Color32;
use file_id::FileId;
use std::path::Path;
use std::sync::Arc;
use uuid::Uuid;

/// Eventos de operaciones sobre el sistema de archivos y cambios de
/// estado en los medios emitidos a través del bus de eventos de `Blaze`
#[derive(Debug)]
pub enum FileOperation {
    /// Desplaza los elementos `«sources»` hacia el directorio `«dest»`
    Move {
        sources: Vec<Arc<Path>>,
        dest: Arc<Path>,
    },

    /// Copia elementos `«sources»` hacia el directorio `«dest»`
    /// conservando los originales
    Copy {
        sources: Vec<Arc<Path>>,
        dest: Arc<Path>,
    },

    /// Finaliza un pegado tras cortar, indicando las rutas originales (`«sources»`)
    /// y sus ubicaciones resultante (`«final_targets»`)
    PasteCut {
        sources: Vec<Arc<Path>>,
        final_targets: Vec<Arc<Path>>,
    },

    /// Finaliza un pegado tras copiar, indicando las rutas creadas en `«final_targets»`
    PasteCopy { final_targets: Vec<Arc<Path>> },

    /// Renombra o reubica una entrada de `«original_path»` a `«new_path»`
    Rename {
        original_path: Arc<Path>,
        new_path: Arc<Path>,
    },

    /// Envía los elementos `«(nombre, ruta)»` a la papelera del sistema
    Trash { files: Vec<(Box<str>, Arc<Path>)> },

    /// Crea un nuevo directorio en `«path»`
    CreateDir { path: Arc<Path> },

    /// Crea un archivo vacío en `«path»`
    CreateFile { path: Arc<Path> },

    /// Solicita refrescar el listado de archivos de la vista actual
    Update,

    /// Actualiza el tamaño calculado en un directorio `«full_path»`
    UpdateDirSize {
        full_path: Arc<Path>,
        size: u64,
        tab_id: Uuid,
    },

    /// Restaura desde la papelera los archivos identificados por sus nombres `«file_names»`
    RestoreDeletedFiles { file_names: Vec<String> },

    /// Notifica que los metadatos extendidos de `«full_path»` ya están disponibles
    /// para mostrarse
    ExtendedInfoReady { full_path: Arc<Path> },

    /// Extrae el archivo comprimido `«entry»` dentro del directorio de destino `«dest_dir»`
    ExtractHere {
        entry: Arc<FileEntry>,
        dest_dir: Arc<Path>,
    },

    /// Cambia el directorio activo de la navegación a `«Arc<Path>»`
    NavigateTo(Arc<Path>),

    /// Abre el archivo indicado en `«path»` aplicando el modo de apertura definido en [`OpenIntent`]
    OpenFileByPath {
        /// Ruta del archivo que se desea abrir
        path: Arc<Path>,
        /// Modo o estrategia de apertura que determina cómo gestionar el archivo
        intent: OpenIntent,
    },

    /// Notifica un cambio en los dispositivos de almacenamiento montados o conectados
    DisksChanged,
}

/// Solicitudes de confirmación modal antes de ejecutar una
/// acción potencialmente destructiva o de desplazamiento masivo
#[derive(Debug)]
pub enum SureTo {
    /// Pide confirmar el movimiento de `«files»` `«(nombre, ruta)»`. `«is_copy»` decide si el resultado es move o Copy
    SureToMove {
        files: Vec<(Box<str>, Arc<Path>)>,
        dest: Arc<Path>,
        is_copy: bool,
    },

    /// Pide confirmar el borrado permanente de `«files»` `«(nombre, ruta)»`
    SureToDelete {
        files: Vec<(Box<str>, Arc<Path>)>,
        tab_id: Uuid,
    },
}

/// Conflictos detectados durante operaciones de creación, copia o movimiento de archivos
#[derive(Debug)]
pub enum FileConflict {
    /// Ya existe una entrada con el mismo `«name»` en la ruta de destino `«path»`
    AlreadyExist { name: String, path: Arc<Path> },
}

/// Eventos dirigidos a la capa de la interfaz para abrir diálogos, notificaciones
/// visores o actualizar el estado visual
pub enum UiEvent {
    /// Abre el selector de aplicaciones externas para abrir el archivo en `«path»`
    OpenWithSelector { path: Arc<Path> },

    /// Notifica que la miniatura asociada a `«full_path»` ha terminado de generarse
    ThumbnailReady { full_path: Arc<Path> },

    /// Muestra u oculta el visor de la vista previa de imágenes
    ShowImagePvw { pvw: Option<Box<ImagePreviewState>> },

    /// Abre un diálogo de confirmación según la variante [`SureTo`]
    SureTo(SureTo),

    /// Envía mensajes de estado o progreso del sistema de actualizaciones a la interfaz
    UpdateMessages(Box<UpdateMessages>),

    /// Muestra el diálogo de resolución ante un [`FileConflict`]
    FileConflict(Box<FileConflict>),

    /// Muestra un mensaje de error al usuario
    ShowError(Box<str>),

    /// Solicita confirmación al usuario antes de abrir `«path»` según
    /// el resultado del análisis de riesgo («[`Verdict`]»)
    OpenerNeedsConfirmation { path: Arc<Path>, verdict: Verdict },

    /// Muestra un diálogo informativo genérico con `«title»` y `«message»`
    ShowGeneric { title: Box<str>, message: Box<str> },

    /// Abre el selector de color personalizado para la carpeta
    ShowFolderColorSelector { folder_id: FileId },

    /// Muestra el diálogo para instalar la `Blaze` en el sistema
    ShowWantToInstall,

    /// Abre la vista de configuración de `Blaze`
    OpenConfigs,

    /// Reenvía una acción relacionada con las etiquetas de acceso rápido
    QuickTagEvent(QuickTagEvent),

    /// Solicita confirmar o incializar la descarga de `«url»` dentro del directorio
    /// `«cwd»`
    WantToDownload {
        mime: Box<str>,
        url: Box<str>,
        cwd: Arc<Path>,
    },

    /// Abre el reproductor multimedia interno con el recurso `«media_path»`
    OpenMediaPlayer {
        media_path: Arc<Path>,
        media_name: Box<str>,
        is_audio_only: bool,
    },
}

/// Eventos de gestión sobre las etiquetas de acceso rápido [`QuickLinks`]
pub enum QuickTagEvent {
    /// Crea una nueva etiqueta con el nombre `«title»`  y color temporal `«temp_color»`
    CreateNewTag { title: String, temp_color: Color32 },

    /// Añade la colección de accesos rápidos a una etiqueta
    AddQuickLinkToTag { quicks: Vec<QuickLinks> },

    /// Actualiza el nombre y color de la etiqueta
    EditCurrentTag {
        id: Uuid,
        title: String,
        temp_color: Color32,
    },

    /// Elimina la etiqueta identificada por `«id»`
    DeleteCurrentTag { title: Box<str>, id: Uuid },

    /// Elimina el acceso rápido `«quick_id»` perteneciente a la etiqueta `«tag_id»`
    DeleteQuickLink {
        tag_id: Uuid,
        quick_title: Box<str>,
        quick_id: Uuid,
    },

    /// Modifica el título y color del acceso rápido dentro de la etiqueta
    EditCurrentQuickLink {
        tag_id: Uuid,
        quick_id: Uuid,
        title: String,
        temp_color: Color32,
    },
}
