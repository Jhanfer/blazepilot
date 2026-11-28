#![allow(unused)]
use crate::core::system::knowndirs::knowndirs_manager::KnownDirsManager;
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

static COUNTER: AtomicU64 = AtomicU64::new(0);
/// Directorio temporal aislado que se elimina recursivamente
pub struct TempDir(Arc<Path>);

impl TempDir {
    /// Crea un nuevo directorio único en el directorio temporal
    /// usando un `prefix`, el PID del proceso y un contador atómico
    ///
    /// # Panics
    ///
    /// Entra en pánico si el directorio ya existe o no se
    /// puede crear en el sistema de archivos
    pub fn new(prefix: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("{prefix}-{}-{n}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        Self(path.into())
    }

    /// Devuelve la ruta del directorio temporal
    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Inicializa [`KnownDirsManager`] y crea un archivo
    /// `sample.txt` (con `«hola»` como contenido) dentro de `dir`
    ///
    /// # Panics
    ///
    /// Entra en pánico si falla la escritura del archivo en `dir`
    pub fn sample_file(&self, dir: &TempDir) -> Arc<Path> {
        KnownDirsManager::init();
        let file = dir.path().join("sample.txt");
        std::fs::write(&file, b"hola").unwrap();
        file.into()
    }
}
/// Elimina recursivamente el directorio creado al destruirse la instancia
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&*self.0);
    }
}
