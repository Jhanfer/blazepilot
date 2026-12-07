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

use crate::core::system::disk_reader::disk::Disk;
use crate::core::system::disk_reader::platform::PlatformDisks;
use crate::core::system::disk_reader::platform::disk_trait::PlatformDisksTrait;
use anyhow::Context;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Mutex as TokioMutex;
use tokio::sync::{MappedMutexGuard, MutexGuard};
use tracing::{debug, error, warn};

/// Gestor de alto nivel que coordina el acceso al backend
/// de almacenamiento de la plataforma y el ciclo de vida del
/// monitor de evento de dispositivos
pub struct DiskManager {
    /// Backend de plataforma inicializando, o `None` si falló su arranque inicial
    disks: Arc<TokioMutex<Option<PlatformDisks>>>,
    /// Evita registrar múltiples tareas de escucha sobre el bus del sistema
    watcher_started: bool,
}

impl DiskManager {
    /// Crea una nueva instancia intentando inicializar el backend [`PlatformDisks`]
    ///
    /// Si la inicialización falla, registra el error y conserva `None` internamente
    /// para que las operaciones posteriores degraden con errores controlados en lugar de abortar el arranque
    pub async fn new() -> Self {
        debug!("Iniciando DiskManager");
        let platform_disks: Option<PlatformDisks> = match PlatformDisks::init().await {
            Ok(ld) => Some(ld),
            Err(e) => {
                error!("Ha ocurrido un error al iniciar PlatformDisks: {e}");
                None
            }
        };

        Self {
            disks: TokioMutex::new(platform_disks).into(),
            watcher_started: false,
        }
    }

    /// Bloquea `disks` y proyecta el guard hacia el [`PlatformDisks`] activo,
    /// o devuelve un errror si el backend no pudo inicializarse
    async fn platform_disks(&self) -> anyhow::Result<MappedMutexGuard<'_, PlatformDisks>> {
        let disks = &self.disks;
        let guard = disks.lock().await;
        MutexGuard::try_map(guard, |opt| opt.as_mut())
            .map_err(|_| anyhow::anyhow!("PlatformDisks no se ha inicializado"))
    }

    /// Arranca el monitor en segundo plano que escucha los cambios de dispositivos
    ///
    /// Es idempotente, es decir, si el monitor ya ha sido inicializado previamente,
    /// retorna `Ok(())` sin crear suscripciones duplicadas
    ///
    /// # Errores:
    ///
    /// Devuelve un error si el backend no está inicializado o si falla
    /// la suscripción a los eventos de `UDisk2`
    pub async fn start_disk_watcher(
        &mut self,
        manager_arc: Arc<TokioMutex<DiskManager>>,
    ) -> anyhow::Result<()> {
        if self.watcher_started {
            debug!("Disk Watcher ya está inicializado");
            return Ok(());
        }
        debug!("Inciando watcher");

        let ld = self.platform_disks().await?;
        ld.start_disk_watcher(manager_arc).await?;
        // libera el bloqueo antes de mutar «self» para respetar
        // las reglas del préstamo
        drop(ld);

        self.watcher_started = true;
        Ok(())
    }

    /// Obtiene la lista actual de discos y particiones visibles
    ///
    /// Si el backend no está incializado o falla la lectura,
    /// lanza una advertencia y devuelve un vector vacío
    pub async fn load_disks(&mut self) -> Vec<Arc<Disk>> {
        let Ok(ld) = self.platform_disks().await else {
            return vec![];
        };

        ld.load_disks().await.unwrap_or_else(|e| {
            warn!("Ha ocurrido un error cargando los discos: {e}");
            vec![]
        })
    }

    /// Monta el sistema de archivos de [`Disk`] y devuelve su ruta de punto de montaje
    ///
    /// # Errores:
    ///
    /// Devuelve un error si el backend no está inicializado o si la operación
    /// de montaje falla
    pub async fn mount_disk(&mut self, disk: &Arc<Disk>) -> anyhow::Result<PathBuf> {
        let ld = self.platform_disks().await?;
        ld.mount(disk).await.with_context(|| {
            format!(
                "PlatformDisks ha fallado en montar el disco: {}",
                disk.display_name
            )
        })
    }

    /// Desmonta el sistema de archivos de [`Disk`] forzando la operación
    /// si `«force»` es `«true»`
    ///
    /// # Errores:
    ///
    /// Devuelve un error si el backend no está inicializado, si el disco no está
    /// montado o está ocupado
    pub async fn unmount_disk(&mut self, disk: &Arc<Disk>, force: bool) -> anyhow::Result<()> {
        let ld = self.platform_disks().await?;
        ld.unmount(disk, force).await.with_context(|| {
            format!(
                "PlatformDisks ha fallado en desmontar el disco: {}",
                disk.display_name
            )
        })
    }

    /// Expulsa de forma segura la unidad física asociada a [`Disk`] y devuelve un
    /// mensaje de confirmación
    ///
    /// # Errores:
    ///
    /// Devuelve un error si el backend no está inicializado, el dispositivo no
    /// corresponde a una unidad física extraíble o falla la expulsión
    pub async fn eject_disk(&mut self, disk: &Arc<Disk>) -> anyhow::Result<String> {
        let ld = self.platform_disks().await?;
        ld.eject(disk).await.with_context(|| {
            format!(
                "PlatformDisks ha fallado en eyectar el disco: {}",
                disk.display_name
            )
        })
    }
}
