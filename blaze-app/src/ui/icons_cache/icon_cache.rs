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

use egui::{Color32, ColorImage, TextureHandle, TextureOptions, Ui, Vec2, vec2};
use lru::LruCache;
use resvg::usvg::Options;
use std::num::NonZeroUsize;

/// Caché LRU de texturas de iconos renderizados por nombre,
/// tamaño y factor de escala
pub struct IconCache {
    cache: LruCache<String, TextureHandle>,
}

impl IconCache {
    /// Crea una caché con capacidad máxima personalizable de texturas
    ///
    /// Si `max_entries` es `0`, utiliza una capcidad por defecto de `500` entradas
    pub fn new(max_entries: usize) -> Self {
        let def_cap = match NonZeroUsize::new(500) {
            Some(cap) => cap,
            None => unreachable!(),
        };
        let cap = NonZeroUsize::new(max_entries).unwrap_or(def_cap);

        Self {
            cache: LruCache::new(cap),
        }
    }

    /// Construye la calve única incluyendo dimensiones en pixeles reales y pixeles por punto (escalado a x10) para invalidar automáticamente cuando cambie el DPI
    /// o el tamaño del icono
    fn make_key(&self, name: &str, ui: &mut Ui, icon_size: Vec2) -> (String, u32, u32) {
        let pixels_per_point = ui.pixels_per_point();
        let w = (icon_size.x * pixels_per_point).round() as u32;
        let h = (icon_size.y * pixels_per_point).round() as u32;
        let scale_key = (pixels_per_point * 10.0).round() as u32;
        (format!("{}-{}x{}-{}ppp", name, w, h, scale_key), w, h)
    }

    /// Helper para insertar en la caché LRU
    fn insert(&mut self, handle: TextureHandle, key: String) {
        self.cache.put(key, handle);
    }

    /// Registra una textura ya cargada generando su clave interna
    /// a partir de `name`, `icon_size` y la escala actual de `ui`
    pub fn insert_no_key(
        &mut self,
        ui: &mut Ui,
        name: &str,
        handle: TextureHandle,
        icon_size: Vec2,
    ) {
        let (key, _, _) = self.make_key(name, ui, icon_size);
        self.insert(handle, key);
    }

    /// Devuelve el [`TextureHandle`] cacheado para `name` al tamaño y
    /// escala actuales, o rasteriza `svg_bytes` y sube la textura a `egui`
    /// si no existe en caché
    pub fn get_or_load(
        &mut self,
        ui: &mut Ui,
        name: &str,
        svg_bytes: &[u8],
        icon_size: egui::Vec2,
    ) -> TextureHandle {
        let (full_key, w, h) = self.make_key(name, ui, icon_size);
        if let Some(texture) = self.cache.get(&full_key) {
            return texture.clone();
        }

        let image = rasterize_svg(svg_bytes, w, h);
        let texture = ui.load_texture(&full_key, image, TextureOptions::LINEAR);

        self.insert(texture.clone(), full_key);

        texture
    }
}

/// Renderiza un SVG a un [`ColorImage`] monocromático blanco,
/// preservando su canal alfa, preparado para ser tintado dinámicamente por `egui` al dibujarse.
///
/// Acota `width` y `height` al rango `1..=4096` pixeles (normalizando ambos a `1` si alguno es `0`)
/// Ante un SVG inválido, dimensiones no positivas o un fallo al reservar el mapa de pixeles,
/// registra la advertencia con `warn` y devuelve una imagen transparente de las dimensiones ya acotadas
fn rasterize_svg(svg_bytes: &[u8], mut width: u32, mut height: u32) -> ColorImage {
    const MAX_SIDE: u32 = 4096;
    // evita dimensiones nulas antes de escalar o reservar el búfer de pixeles
    if width == 0 || height == 0 {
        width = 1;
        height = 1;
    }

    width = width.min(MAX_SIDE);
    height = height.min(MAX_SIDE);

    let blank = |w: u32, h: u32| ColorImage {
        size: [w as usize, h as usize],
        pixels: vec![Color32::TRANSPARENT; (w as usize) * (h as usize)],
        source_size: vec2(w as f32, h as f32),
    };

    let opt = Options::default();
    let tree = match resvg::usvg::Tree::from_data(svg_bytes, &opt) {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!("Ha ocurrido un error al cargar la imagen svg: {e}.");
            return blank(width, height);
        }
    };

    // evita dimensiones cero o escalas negativas al calcular «Transform::from_scale»
    let tree_size = tree.size();
    if tree_size.width() <= 0.0 || tree_size.height() <= 0.0 {
        tracing::warn!("El tamaño del arbol svg no es correcto.");
        return blank(width, height);
    }

    let mut pixmap = match resvg::tiny_skia::Pixmap::new(width, height) {
        Some(p) => p,
        None => {
            tracing::warn!("No se ha podido obtener el pixel map.");
            return blank(width, height);
        }
    };

    let transform = resvg::tiny_skia::Transform::from_scale(
        width as f32 / tree.size().width(),
        height as f32 / tree.size().height(),
    );

    resvg::render(&tree, transform, &mut pixmap.as_mut());

    // descarta el color original del SVG y conserva solo el alfa sobre blanco
    //para que «egui» pueda aplicar cualquier color de tint sin alterar el matiz
    let pixels: Vec<egui::Color32> = pixmap
        .pixels()
        .iter()
        .map(|p| egui::Color32::from_rgba_unmultiplied(255, 255, 255, p.alpha()))
        .collect();

    ColorImage {
        size: [width as usize, height as usize],
        pixels,
        source_size: vec2(width as f32, height as f32),
    }
}
