use thiserror::Error;

/// Errores producidos durante el descubrimiento y gestión de discos
/// mediante `UDisk2` o llamadas del sistema
#[derive(Error, Debug)]
pub enum DiskError {
    /// Fallo de I/O del sistema operativo o al comunicarse con el D-Bus
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// El [`Disk`](crate::core::system::disk_reader::disk::Disk) no tiene
    /// asignado un nodo de dispositivo (`/dev/..`)
    #[error("El disco no tiene dispositivo")]
    NoDevice,

    /// Se ha intentado desmontar un sistema de archivos que no tiene puntos
    /// de montaje activos
    #[error("El disco no está montado")]
    NotMounted,

    /// `UDisk2` ha rechazado la operación porque el dispositivo está en uso
    #[error("Dispositivo ocupado")]
    Busy,

    /// Otros errores no categorizados procedentes de D-Bus o `UDisk2`
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

/// Convierte un [`zbus::Error`] en [`DiskError`], identificando errores
/// de dispositivos ocupados emitidos por `UDisk2` (`*.DeviceBusy`)
/// como [`DiskError::Busy`]
pub fn map_dbus(e: zbus::Error) -> DiskError {
    if let zbus::Error::MethodError(name, _, _) = &e
        && name.as_str().ends_with("DeviceBusy")
    {
        return DiskError::Busy;
    }
    DiskError::Other(e.into())
}

/// Alias de resultado estándar para las operaciones de gestiòn de discos
pub type DiskResult<T> = Result<T, DiskError>;
