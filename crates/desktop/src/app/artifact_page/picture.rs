//! The page's last frame, on the graphics card, and what each new one changes of it.

use anyhow::Result;
use gpui::{Bounds, DevicePixels, DynamicTexture, Pixels, Window, point, size};
use murdock_page_lines::{Frame, Rect};

#[derive(Default)]
pub(super) struct Picture {
    texture: Option<(DynamicTexture, (u32, u32))>,
}

impl Picture {
    /// Put the changed pixels of `f` in. A frame of a new size is whole (`Turns`), and starts a new one.
    pub(super) fn put(&mut self, f: &Frame, changed: &[u8], window: &mut Window) -> Result<()> {
        let device = |n: u32| DevicePixels(n as i32);
        if let Some((texture, at)) = self.texture
            && at == (f.w, f.h)
        {
            let Rect { x, y, w, h } = f.changed;
            let bounds = Bounds { origin: point(device(x), device(y)), size: size(device(w), device(h)) };
            return window.update_dynamic_texture(texture, bounds, changed, f.stride() as u32);
        }
        let new =
            window.create_dynamic_texture(size(device(f.w), device(f.h)), changed, f.stride() as u32)?;
        if let Some((old, _)) = self.texture.replace((new, (f.w, f.h))) {
            window.remove_dynamic_texture(old);
        }
        window.refresh();
        Ok(())
    }

    /// Its size in pixels, once there is one.
    pub(super) fn size(&self) -> Option<(u32, u32)> {
        self.texture.map(|(_, size)| size)
    }

    pub(super) fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) -> Result<()> {
        self.texture.map_or(Ok(()), |(texture, _)| window.paint_dynamic_texture(bounds, texture))
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        if let Some((old, _)) = self.texture.take() {
            old.remove();
        }
    }
}
