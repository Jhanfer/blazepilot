use crate::core::system::disk_reader::{
    disk::Disk, disk_manager::DiskManager, platform::error::DiskResult,
};
use std::{path::PathBuf, sync::Arc};
use tokio::sync::Mutex;

#[allow(unused)]
use crate::core::system::disk_reader::platform::error::DiskError;

/// Interfaz de abstracción por plataforma para el descubrimiento,
/// montaje, y monitoreo de dispositivos de almacenamiento
pub trait PlatformDisksTrait: Sized {
    /// Inicializa el backend nativo de almacenamiento de la plataforma
    ///
    /// # Errores:
    ///
    /// Devuelve un [`DiskError`] si no es posible conectar
    /// con el servicio del sistema o inicializar los recursos
    /// necesarios
    async fn init() -> DiskResult<Self>;

    /// Descubre y devuelve los dispositivos de almacenamiento visibles y válidos
    /// del sistema
    ///
    /// # Errores:
    ///
    /// Devuelve un [`DiskError`] si falla la consulta de dispositivos del sistema
    /// operativo
    async fn load_disks(&self) -> DiskResult<Vec<Arc<Disk>>>;

    /// Monta el sistema de archivos asociados a [`Disk`] y devuelve su punto de montaje
    ///
    /// Si el dispositivo ya está montado, devuelve su punto de montaje activo sin
    /// volver a ejecutar la operación
    ///
    /// # Errores:
    ///
    /// Devuelve un [`DiskError`] si el disco carece de nodo de dispositivo, si no
    /// expone un sistema de archivos montable o si la operación del sistema es rechazada
    async fn mount(&self, disk: &Disk) -> DiskResult<PathBuf>;

    /// Desmonta el sistema de archivos asociado a [`Disk`]
    ///
    /// Cuando `«force»` es `«true»`, solicita un desmontaje forzado si la plataforma
    /// lo soporta
    ///
    /// Devuelve un [`DiskError::NotMounted`] si el volumen no tiene puntos
    /// de montaje activos, [`DiskError::Busy`] si está en uso y no se fuerza, o el
    /// error correspondiente del backend
    async fn unmount(&self, disk: &Disk, force: bool) -> DiskResult<()>;

    /// Expulsa de forma segura la unidad física asociada a [`Disk`]
    /// y devuelve un mensaje descriptivo
    ///
    /// # Errores:
    ///
    /// Devuelve un [`DiskError`] si el dispositivo no admite la expulsión,
    /// no está respaldado por una unidad física o la operación falla
    async fn eject(&self, disk: &Disk) -> DiskResult<String>;

    /// Inicia una tarea en segundo plano que escucha evento de conexión y
    /// desconexión de dispositivos para actualizar `manage_arc` y notificar
    /// los cambios a la UI
    ///
    /// # Errores:
    ///
    /// Devuelve un error si no es posible suscribirse a los eventos del sistema
    async fn start_disk_watcher(&self, manager_arc: Arc<Mutex<DiskManager>>) -> anyhow::Result<()>;
}
