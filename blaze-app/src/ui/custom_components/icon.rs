use crate::ui::icons_cache::icon_cache::IconCache;
use egui::{Color32, Id, Rect, Sense, TextureHandle, TextureId, Ui, Vec2, pos2};
use parking_lot::Mutex;
use std::sync::Arc;

/// Fuente de la textura del icono
enum IconSource<'a> {
    /// Datos en bruto. La carga delega a la caché compartida
    /// en el momento del render
    Bytes {
        name: &'a str,
        bytes: &'a [u8],
        cache: Arc<Mutex<IconCache>>,
    },
    /// Textura ya resuelta. Se dibuja directamente
    Texture {
        handle: TextureHandle,
        register_as: Option<(&'a str, Arc<Mutex<IconCache>>)>,
    },
}

/// Widget builder para renderizar iconos
///
/// Puede construirse de dos maneras:
/// - [`BlazeIcon::from_bytes`]: a partir del nombre y los bytes del archivo
///   de imagen (resolución vía [`IconCache`])
/// - [`BlazeIcon::from_texture`] / [`BlazeIcon::from_texture_cached`]: a partir
///   de un [`TextureHandle`] ya cargado. La variante `_cached` además registra
///   el handle en la caché para que otras llamadas lo reutilicen.
pub(crate) struct BlazeIcon<'a> {
    id: Id,
    ui: &'a mut Ui,
    source: IconSource<'a>,
    size: Vec2,
    tint: Color32,
}

impl<'a> BlazeIcon<'a> {
    /// Crea un icono a partir de `(nombre, bytes)`
    ///
    /// La textura se resuelve desde el [`IconCache`]
    pub(crate) fn from_bytes(
        ui: &'a mut Ui,
        icon_data: (&'a str, impl Into<&'a [u8]>),
        icon_cache: Arc<Mutex<IconCache>>,
    ) -> Self {
        let (name, bytes) = icon_data;
        let bytes = bytes.into();
        Self {
            id: ui.id().with(format!("{:?}_{}", bytes, name)),
            ui,
            source: IconSource::Bytes {
                name,
                bytes,
                cache: icon_cache,
            },
            size: Vec2::splat(20.0),
            tint: Color32::WHITE,
        }
    }

    /// Crea un icono a partir de un [`TextureHandle`] ya cargado
    /// y guardándolo en la caché compartida bajo `cache_key`
    pub(crate) fn from_texture(
        ui: &'a mut Ui,
        name: &'a str,
        handle: TextureHandle,
        icon_cache: Arc<Mutex<IconCache>>,
    ) -> Self {
        Self {
            id: ui.id().with(handle.id()),
            ui,
            source: IconSource::Texture {
                handle,
                register_as: Some((name, icon_cache)),
            },
            size: Vec2::splat(20.0),
            tint: Color32::WHITE,
        }
    }

    /// Sobreescribe el [`Id`] único del icono en egui
    pub fn id(mut self, id: impl Into<Id>) -> Self {
        self.id = id.into();
        self
    }

    /// Establece las dimensiones con las que se renderizará el icono
    pub fn size(mut self, size: impl Into<Vec2>) -> Self {
        self.size = size.into();
        self
    }

    /// Aplica un tinte de color sobre la textura del icono
    pub fn tint(mut self, tint: impl Into<Color32>) -> Self {
        self.tint = tint.into();
        self
    }

    /// Reserva el espacio correspondiente en lel layout [`Ui`] y pinta el icono
    pub fn show(&mut self) {
        let (rect, _) = self.ui.allocate_exact_size(self.size, Sense::hover());
        self.paint_rect_internal(rect);
    }

    /// Dibuja el icono en una región determinada sin reservar espacio en el layout [`Ui`]
    pub fn show_at(&mut self, rect: Rect) {
        self.paint_rect_internal(rect);
    }

    /// Consume el builder y dibuja el icono en un [`Rect`] específico
    #[allow(unused)]
    pub fn paint_at(mut self, rect: Rect) {
        self.paint_rect_internal(rect);
    }

    /// Resuelve el [`TextureId`] según la fuente del icono
    ///
    /// - `bytes`: consulta o carga en la caché compartida con el tamaño actual
    /// - `texture`: si trae `register_at`, lo inserta en la caché con [`Self::size`]
    fn texture_id(&mut self) -> TextureId {
        match &self.source {
            IconSource::Bytes { name, bytes, cache } => cache
                .lock()
                .get_or_load(self.ui, name, bytes, self.size)
                .id(),
            IconSource::Texture {
                handle,
                register_as,
            } => {
                if let Some((name, cache)) = register_as {
                    cache
                        .lock()
                        .insert_no_key(self.ui, name, handle.clone(), self.size);
                }
                handle.id()
            }
        }
    }

    /// Pinta la imagen ajustando los límites del [`Rect`] a pixeles enteros
    fn paint_rect_internal(&mut self, rect: Rect) {
        let tex_id = self.texture_id();

        // redondea las esquinas para evitar borrosidad por subpixel
        let rounded_rect = Rect::from_min_max(
            pos2(rect.min.x.round(), rect.min.y.round()),
            pos2(rect.max.x.round(), rect.max.y.round()),
        );

        // mapea las textura completa dentro del rect de destino
        self.ui.painter().image(
            tex_id,
            rounded_rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            self.tint,
        );
    }
}
