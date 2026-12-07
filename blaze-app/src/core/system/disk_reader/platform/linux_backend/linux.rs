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

use crate::core::runtime::bus_structs::FileOperation;
use crate::core::runtime::event_bus::Dispatcher;
use crate::core::system::disk_reader::platform::PlatformDisksTrait;
use crate::core::system::disk_reader::platform::error::{DiskError, DiskResult, map_dbus};
use crate::core::system::{
    clipboard::global_clipboard::TOKIO_RUNTIME, disk_reader::disk::Disk,
    disk_reader::disk_manager::DiskManager,
};
use libc::statvfs64;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::time::{Duration, Instant};
use std::{collections::HashMap, ffi::CString, num::NonZeroUsize, path::PathBuf, sync::Arc};
use tokio::sync::Mutex as TokioMutex;
use tokio_stream::StreamExt;
use tracing::{debug, warn};
use udisks2::{Client, filesystem::FilesystemProxy};
use zbus::OwnedVariant;
use zbus::{
    Connection, MatchRule, MessageStream, ObjectPath, OwnedObjectPath, Variant, fdo::ManagedObjects,
};

// Interfaces D-Bus de UDisk2 inspeccionadas para clasificar cada objeto del bloque,
// distinguir unidades físicas de partiones y consultar sistemas de archivos
const IFACE_BLOCK: &str = "org.freedesktop.UDisks2.Block";
const IFACE_DRIVE: &str = "org.freedesktop.UDisks2.Drive";
const IFACE_PARTITION: &str = "org.freedesktop.UDisks2.Partition";
const IFACE_SYSTEM_PARTITION: &str = "org.freedesktop.UDisks2.SystemPartition";
const IFACE_PARTITION_TABLE: &str = "org.freedesktop.UDisks2.PartitionTable";
const IFACE_FILESYSTEM: &str = "org.freedesktop.UDisks2.Filesystem";

/// Mapa indexado por ruta D-Bus que conserva únicamente las interfaces de UDisk2
/// relevantes y sus propiedades para evitar búsquedas repetidas durante el escaneo
type RelevantObjects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedVariant>>>;

/// Lista de las interfaces relevantes conservadas durante el escaneo
const RELEVANT_IFACES: &[&str] = &[
    IFACE_BLOCK,
    IFACE_DRIVE,
    IFACE_PARTITION,
    IFACE_PARTITION_TABLE,
    IFACE_FILESYSTEM,
    IFACE_SYSTEM_PARTITION,
];

/// Cliente de alto nivel sobre `UDisk2` para descubrir, consultar, montar, desmontar
/// expulsar y monitorizar dispositivos de almacenamiento en Linux mediante D-Bus
pub struct LinuxDisks {
    client: Client,
}

impl LinuxDisks {
    // Extractores tipados sobre el diccionario de propiedades D-Bus («OwnedVariant»)
    fn iface<'a>(
        &self,
        objects: &'a RelevantObjects,
        path: &OwnedObjectPath,
        iface_name: &str,
    ) -> Option<&'a HashMap<String, OwnedVariant>> {
        objects.get(path)?.get(iface_name)
    }

    fn get_str<'a>(&self, props: &'a HashMap<String, OwnedVariant>, key: &str) -> Option<&'a str> {
        <&str>::try_from(props.get(key)?).ok()
    }

    fn get_u64(&self, props: &HashMap<String, OwnedVariant>, key: &str) -> Option<u64> {
        u64::try_from(props.get(key)?).ok()
    }

    fn get_bool(&self, props: &HashMap<String, OwnedVariant>, key: &str) -> Option<bool> {
        bool::try_from(props.get(key)?).ok()
    }

    // «OwnedVariant» no implementa «Clone», así que «try_clone()» puede fallar
    // si el variant contiene file descriptors cerrados o no duplicables
    fn get_bytes(&self, props: &HashMap<String, OwnedVariant>, key: &str) -> Option<Vec<u8>> {
        Vec::<u8>::try_from(props.get(key)?.try_clone().ok()?).ok()
    }

    /// Filtra el volcado completo de `ObjectManager` conservando solo los objetos
    /// que implementan al menos una interfaz de [`RELEVANT_IFACES`]
    fn filter_relevant(&self, objects: ManagedObjects) -> RelevantObjects {
        objects
            .into_iter()
            .filter_map(|(path, ifaces)| {
                let kept: HashMap<String, HashMap<String, OwnedVariant>> = ifaces
                    .into_iter()
                    .filter(|(name, _)| RELEVANT_IFACES.contains(&name.as_str()))
                    .map(|(name, props)| (name.to_string(), props))
                    .collect();
                if kept.is_empty() {
                    None
                } else {
                    Some((path, kept))
                }
            })
            .collect()
    }

    /// Evalúa un Objeto D-Bus de dispositivo de bloque y construye un [`Disk`] si
    /// cumple con los criterios de visibilidad y validez
    ///
    /// Descarta:
    /// - Dispositivosmarcados con `HintIgnore` o nodos virtuales (`loop`, `zram`)
    /// - Volúmenes menores a 1 MiB o particiones `swap`
    /// - Dispositivos que actúan como tabla de particiones en sí mismos
    /// - Dispositivos que no son particiones ni pertenecen a una unidad extraíble (`removable`, `usb`, `ieee1294`)
    ///   Objetos sin interfaz `FileSystem` ni `SystemPartition`
    /// - Dispositivos sin etiqueta (`IdLabel`) ni punto de montaje activo
    fn process_block_device(
        &self,
        path: &OwnedObjectPath,
        objects: &RelevantObjects,
    ) -> Option<Disk> {
        let t = std::time::Instant::now();
        let block_props = self.iface(objects, path, IFACE_BLOCK)?;

        if self.get_bool(block_props, "HintIgnore").unwrap_or(false) {
            return None;
        }

        // UDisk2 codifica las rutas de dispositivos y puntos de montaje como
        // arrays de bytes terminados en NUL (`\0`)
        let device = String::from_utf8_lossy(&self.get_bytes(block_props, "Device")?)
            .trim_end_matches('\0')
            .to_string();
        // filtro por si el gestor devuelve dispositivos virtuales no filtrados previamente
        if device.is_empty()
            || device == "/dev/"
            || device.starts_with("/dev/loop")
            || device.starts_with("/dev/zram")
        {
            return None;
        }

        let size = self.get_u64(block_props, "Size").unwrap_or(0);
        if size < 1_048_576 {
            return None;
        }

        let idtype_opt = self
            .get_str(block_props, "IdType")
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if idtype_opt.as_deref() == Some("swap") {
            return None;
        }

        // un disco completo con tabla de particiones se ignora y se procesan
        // sus particiones individuales, salvo en medios extraíbles sin tabla que
        // llegan hasta la comprobación siguiente
        if self.iface(objects, path, IFACE_PARTITION_TABLE).is_some() {
            return None;
        }

        let is_partition = self.iface(objects, path, IFACE_PARTITION).is_some();

        // la propiedad «Drive» apunta a «/» cuando el bloque no está respadado
        // por una unidad física
        let is_removable = block_props
            .get("Drive")
            .and_then(|v| <&str>::try_from(v).ok())
            .filter(|drive_path| *drive_path != "/")
            .and_then(|drive_path| {
                let drive_path = OwnedObjectPath::try_from(drive_path).ok()?;
                let drive_props = self.iface(objects, &drive_path, IFACE_DRIVE)?;
                let removable = self.get_bool(drive_props, "Removable").unwrap_or(false);
                let bus = self.get_str(drive_props, "ConnectionBus").unwrap_or("");
                Some(removable || bus == "usb" || bus == "ieee1394")
            })
            .unwrap_or(false);

        if !is_partition && !is_removable {
            return None;
        }

        if self.iface(objects, path, IFACE_FILESYSTEM).is_none()
            && self.iface(objects, path, IFACE_SYSTEM_PARTITION).is_none()
        {
            return None;
        }

        let label_opt = self
            .get_str(block_props, "IdLabel")
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let name = self
            .get_str(block_props, "HintName")
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let uuid_opt = self
            .get_str(block_props, "IdUUID")
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let kernel_name = device
            .trim_matches('\0')
            .split("/")
            .last()
            .filter(|s| !s.is_empty());

        let (mountpoint, available, total, used_percent) = self.read_fs_info(objects, path, size);

        if label_opt.is_none() && mountpoint.is_none() {
            return None;
        }

        let is_system = self.check_is_system(mountpoint.as_deref());

        let display_name = if mountpoint.as_deref() == Some("/") {
            "/".to_string()
        } else {
            label_opt
                .as_deref()
                .or(name.as_deref())
                .or(kernel_name)
                .or(mountpoint.as_deref())
                .unwrap_or(device.as_str())
                .to_string()
        };

        debug!("Process_block_device {display_name} : {:?}", t.elapsed());
        Some(Disk {
            display_name,
            device: Some(device),
            idtype: idtype_opt,
            label: label_opt,
            uuid: uuid_opt,
            mountpoint,
            available,
            total,
            used_percent,
            is_removable,
            is_partition,
            size,
            is_system,
        })
    }

    /// Obtiene el primer punto de montaje activo y las métricas de espacio del sistema de archivos
    ///
    /// Si el volumen no está montado o `statvfs64` falla, devuelve `(None, 0, fallback_size, 0.0)`
    fn read_fs_info(
        &self,
        objects: &RelevantObjects,
        path: &OwnedObjectPath,
        fallback_size: u64,
    ) -> (Option<String>, u64, u64, f32) {
        let t = std::time::Instant::now();
        let Some(fs_props) = self.iface(objects, path, IFACE_FILESYSTEM) else {
            return (None, 0, fallback_size, 0.0);
        };

        let Some(mount_points) = fs_props
            .get("MountPoints")
            .and_then(|v| v.try_clone().ok())
            .and_then(|v| Vec::<Vec<u8>>::try_from(v).ok())
        else {
            return (None, 0, fallback_size, 0.0);
        };

        let Some(mp_bytes) = mount_points.first() else {
            return (None, 0, fallback_size, 0.0);
        };

        let mp = String::from_utf8_lossy(mp_bytes)
            .trim_matches('\0')
            .to_string();
        if mp.is_empty() {
            return (None, 0, fallback_size, 0.0);
        }

        let (avail, total, perc) = self.get_fs_usage(&mp).unwrap_or((0, fallback_size, 0.0));

        debug!("read_fs_info: mountpoint D-Bus {:?}", t.elapsed());
        (Some(mp), avail, total.max(fallback_size), perc)
    }

    fn check_is_system(&self, mountpoint: Option<&str>) -> bool {
        const SYSTEM_PATHS: &[&str] = &[
            "/",
            "/home",
            "/boot",
            "/boot/efi",
            "/var",
            "/etc",
            "/tmp",
            "/usr",
        ];
        mountpoint.is_some_and(|mp| SYSTEM_PATHS.contains(&mp) || mp.starts_with("/snap/"))
    }

    /// Consulta el espacio disponible, el tamaño total y el porcentaje usado de
    /// un punto de montaje mediante `statvfs64`
    ///
    /// Devuelve `None` si la ruta no existe, contiene bytes nulos o la llamada
    /// al sistema falla
    fn get_fs_usage(&self, mountpoint: &str) -> Option<(u64, u64, f32)> {
        let t = std::time::Instant::now();
        let path = PathBuf::from(mountpoint).canonicalize().ok()?;
        let path_cstring = CString::new(path.to_string_lossy().as_bytes()).ok()?;

        // SAFETY: «stat» se inicializa a cero y es una estructura POD válida para «statvfs64»
        // «path_cstring» es un puntero válido terminado en NUL durante toda la llamada
        unsafe {
            let mut stat: statvfs64 = std::mem::zeroed();

            if statvfs64(path_cstring.as_ptr(), &mut stat) == 0 {
                let block_size = stat.f_frsize;
                let total = stat.f_blocks as u64 * block_size;
                // «f_bavail» refleja bloques disponibles para procesos sin privilegios (excluye la reserva de root)
                let available = stat.f_bavail as u64 * block_size;

                let free = stat.f_bfree as u64 * block_size;
                let used = total.saturating_sub(free);

                let used_percent = if total > 0 {
                    (used as f32 / total as f32) * 100.0
                } else {
                    0.0
                };
                debug!("Stat: {:?}", t.elapsed());
                Some((available, total, used_percent))
            } else {
                debug!("Stat: {:?}", t.elapsed());
                None
            }
        }
    }

    /// Construye la ruta de objeto D-Bus de UDisk2 correspondiente a un nodo `/dev/<nombre>`
    fn block_devices_path(&self, device: &str) -> DiskResult<ObjectPath<'static>> {
        let dev_name = device.trim_start_matches("/dev/");
        ObjectPath::try_from(format!(
            "/org/freedesktop/UDisks2/block_devices/{}",
            dev_name
        ))
        .map_err(map_dbus)
    }

    /// Extrae la ruta del nodo del dispositivo (por ej `«/dev/sda1»`) o devuelve
    /// [`DiskError::NoDevice`]
    fn device_of<'a>(&self, disk: &'a Disk) -> DiskResult<&'a str> {
        disk.device.as_deref().ok_or(DiskError::NoDevice)
    }

    /// Resuelve y devuelve el proxy D-Bus `org.freedesktop.UDisk2.FileSystem` asociado a [`Disk`]
    ///
    /// # Errores:
    ///  
    /// Devuelve [`DiskError::NoDevice`] si el disco carece de ruta de dispositivo,
    /// o [`DiskError::Other`] si la ruta D-Bus resultante no es válida o el objeto
    /// no expone la interfaz de sistema de archivos
    async fn filesystem_for(&self, disk: &Disk) -> DiskResult<FilesystemProxy<'_>> {
        let block_path = self.block_devices_path(self.device_of(disk)?)?;
        // «Client::object» devuelve «Result<_, Infallibe>» por lo que
        // la rama de error es inalcanzable
        let object = self
            .client
            .object(block_path)
            .unwrap_or_else(|e| match e {});
        object
            .filesystem()
            .await
            .map_err(|e| DiskError::Other(e.into()))
    }

    /// Consulta los puntos de montaje activos del sistema de archivos `UDisk2`
    ///
    /// Limpia los bytes nulos terminales (`\0`) de cada entrada devuelta por D-Bus
    /// y los recolecta en un único [`PathBuf`] (lo que concatena las rutas si existe más de un punto de montaje)
    ///
    /// # Errores:
    ///
    /// Devuelve un [`DiskError`] mapeado desde el fallo de comunicación D-Bus
    /// si falla la lectura de la propiedad `MountPoints`
    async fn mount_points(&self, fs: &FilesystemProxy<'_>) -> DiskResult<PathBuf> {
        let raw = fs
            .mount_points()
            .await
            .map_err(|e| map_dbus(zbus::Error::from(std::io::Error::other(e.to_string()))))?;
        Ok(raw
            .into_iter()
            .map(|mut bytes| {
                while bytes.last() == Some(&0) {
                    bytes.pop();
                }
                PathBuf::from(OsStr::from_bytes(&bytes))
            })
            .collect())
    }
}

impl PlatformDisksTrait for LinuxDisks {
    /// Establece la conexión inicial con el servicio `UDisk2` en el bus del sistema
    async fn init() -> DiskResult<Self> {
        debug!("Iniciando LinuxDisks");
        let client = Client::new()
            .await
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        Ok(Self { client })
    }

    /// Enumera y filtra los dispositivos de almacenamiento activos en `UDisk2`,
    /// ordenados alfabéticamente por su nodo de dispositivo (`/dev/...`)
    async fn load_disks(&self) -> DiskResult<Vec<Arc<Disk>>> {
        let t = std::time::Instant::now();
        let manager = self.client.manager();

        let block_paths = match manager.get_block_devices(HashMap::new()).await {
            Ok(paths) => paths,
            Err(e) => {
                warn!("Error al obtener block devices: {}", e);
                return Err(DiskError::Io(std::io::Error::other(e)));
            }
        };

        debug!("UDisks2 devolvió {} block devices", block_paths.len());

        let objects = self
            .client
            .object_manager()
            .get_managed_objects()
            .await
            .map_err(|e| DiskError::Io(std::io::Error::other(e)))?;

        let objects = self.filter_relevant(objects);

        let mut new_partitions: Vec<Arc<Disk>> = block_paths
            .into_iter()
            .filter(|p| {
                let name = p.as_str().rsplit("/").next().unwrap_or("");
                !name.starts_with("loop") && !name.starts_with("zram")
            })
            .filter_map(|path| self.process_block_device(&path, &objects))
            .map(Into::into)
            .collect();

        new_partitions.sort_by_key(|d| d.device.clone().unwrap_or_default());
        debug!("Procesadas {} entradas válidas", new_partitions.len());
        debug!("scan: {:?}", t.elapsed());

        Ok(new_partitions)
    }

    /// Monta el sistema de archivos de [`Disk`] mediante `UDisk2` y
    /// devuelve su punto de montaje
    ///
    /// Si el dispositivo ya cuenta con al menos un punto de montaje activo,
    /// devuelve el primero sin invocar nueva operación de montaje
    async fn mount(&self, disk: &Disk) -> DiskResult<PathBuf> {
        let fs = self.filesystem_for(disk).await?;

        if let Some(existing) = self.mount_points(&fs).await?.iter().next() {
            return Ok(existing.into());
        }

        let options: HashMap<&str, Variant<'_>> = HashMap::new();
        let mp = fs
            .mount(options)
            .await
            .map_err(|e| map_dbus(zbus::Error::from(std::io::Error::other(e.to_string()))))?;
        Ok(PathBuf::from(mp))
    }

    /// Desmonta el sistema de archivos de [`Disk`] mediante `UDisk2`
    ///
    /// Devuelve [`DiskError::NotMounted`] si el dispositivo no tiene puntos
    /// de montaje activos. Cuando `«force»` es `«true»`, pasa la opción `«force»` a `UDisk2`
    async fn unmount(&self, disk: &Disk, force: bool) -> DiskResult<()> {
        let fs = self.filesystem_for(disk).await?;

        if self.mount_points(&fs).await?.is_empty() {
            return Err(DiskError::NotMounted);
        }

        let mut options: HashMap<&str, Variant<'_>> = HashMap::new();
        if force {
            options.insert("force", Variant::Bool(true));
        }

        fs.unmount(options)
            .await
            .map_err(|e| map_dbus(zbus::Error::from(std::io::Error::other(e.to_string()))))
    }

    /// Expulsa de forma segura la unidad física (`Drive`) asociada al dispositivo
    /// de bloque
    ///
    /// Solicita la expulsión sin interacción de autenticación
    /// (`auth.no_user_interaction`)
    ///
    /// Falla si el disco carece de nodo de dispositivo o no está respaldado
    /// por un objeto `Drive` físico (por ej dispositivos virtuales `loop`)
    async fn eject(&self, disk: &Disk) -> DiskResult<String> {
        let device = disk
            .device
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("El disco no tiene un nodo de dispositivo asignado"))?;

        let block_path = self.block_devices_path(device)?;

        let block_object = self
            .client
            .object(block_path)
            .unwrap_or_else(|e| match e {});
        let block = block_object
            .block()
            .await
            .map_err(|e| map_dbus(zbus::Error::from(std::io::Error::other(e.to_string()))))?;

        let drive_path = block
            .drive()
            .await
            .map_err(|e| map_dbus(zbus::Error::from(std::io::Error::other(e.to_string()))))?;
        if drive_path.as_str() == "/" {
            return Err(DiskError::Other(anyhow::anyhow!(
                "Este dispositivo no tiene un Drive físico asociado (puede ser virtual o loop)"
            )));
        }

        let drive_object = self
            .client
            .object(drive_path)
            .unwrap_or_else(|e| match e {});
        let drive = drive_object
            .drive()
            .await
            .map_err(|e| map_dbus(zbus::Error::from(std::io::Error::other(e.to_string()))))?;

        let mut options = HashMap::new();

        options.insert("auth.no_user_interaction", Variant::Bool(true));

        drive
            .eject(options)
            .await
            .map_err(|e| map_dbus(zbus::Error::from(std::io::Error::other(e.to_string()))))?;

        Ok(format!(
            "Dispositivo {} expulsado de forma segura.",
            disk.display_name
        ))
    }

    /// Inicia una tarea en segundo plano sobre [`TOKIO_RUNTIME`] que escucha señales
    /// D-Bus `InterfacesAdded` e `InterfacesRemoved` emitidas
    /// por `org.freedesktop.UDisk2`
    ///
    /// Agrupa las ráfagas de señales mediante un debouncing con ventana de silencio
    /// de 150ms y un límite máximo de ráfaga de 500ms antes de recargar el estado
    /// en `manager_arc` y notificar [`FileOperation::DisksChanged`] a través de [`Dispatcher`]
    async fn start_disk_watcher(
        &self,
        manager_arc: Arc<TokioMutex<DiskManager>>,
    ) -> anyhow::Result<()> {
        let conn = Connection::system().await?;

        let rule_added = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender("org.freedesktop.UDisks2")
            .interface("org.freedesktop.DBus.ObjectManager")
            .member("InterfacesAdded")
            .build()?;

        let rule_removed = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender("org.freedesktop.UDisks2")
            .interface("org.freedesktop.DBus.ObjectManager")
            .member("InterfacesRemoved")
            .build()?;

        // conectar o expulsar un dispositivo genera múltiples señales D-Bus emcadenadas
        // (Drive, Block, Partition, Filesystem). Se agrupan antes de refrescar la lista
        let stream_added =
            MessageStream::for_match_rule(rule_added, &conn, NonZeroUsize::new(32)).await?;
        let stream_removed =
            MessageStream::for_match_rule(rule_removed, &conn, NonZeroUsize::new(32)).await?;
        let mut events = stream_added.merge(stream_removed);

        const QUIET_WINDOW: Duration = Duration::from_millis(150);
        const MAX_BURST: Duration = Duration::from_millis(500);

        TOKIO_RUNTIME.spawn(async move {
            loop {
                let Some(_first) = events.next().await else {
                    warn!("Disk watcher terminado");
                    break;
                };

                let burst_start = Instant::now();
                let mut last_signal = burst_start;
                let mut signals: u32 = 1;
                let mut max_gap = Duration::ZERO;
                let mut ceiling = false;

                loop {
                    let remaining = MAX_BURST.saturating_sub(burst_start.elapsed());
                    if remaining.is_zero() {
                        ceiling = true;
                        break;
                    }

                    let wait = QUIET_WINDOW.min(remaining);

                    match tokio::time::timeout(QUIET_WINDOW.min(remaining), events.next()).await {
                        Ok(Some(_msg)) => {
                            signals += 1;
                            let gap = last_signal.elapsed();
                            max_gap = max_gap.max(gap);
                            last_signal = Instant::now();
                        }
                        Ok(None) => {
                            warn!("Disk watcher terminado");
                            return;
                        }
                        Err(_) => {
                            //  «wait == QUIET_WINDOW» indica silencio real
                            //  «wait <  QUIET_WINDOW» indica que se alcanzó el límite «MAX_BURST»
                            if wait < QUIET_WINDOW {
                                ceiling = true;
                            }
                            break;
                        }
                    }
                }

                debug!(
                    "Ráfaga: {} señales, duración {:?}, mayor hueco {:?}, ceiling: {}",
                    signals,
                    burst_start.elapsed(),
                    max_gap,
                    ceiling,
                );

                {
                    let mut mgr = manager_arc.lock().await;
                    mgr.load_disks().await;
                }

                Dispatcher::current().send(FileOperation::DisksChanged).ok();
            }
        });

        Ok(())
    }
}
