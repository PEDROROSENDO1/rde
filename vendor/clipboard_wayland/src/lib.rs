//! Implementação de clipboard Wayland para o RocketDesktop.
//!
//! O `smithay-clipboard` original usa uma conexão Wayland separada, que em
//! compositores como o Pila nunca recebe foco de teclado e, portanto, não
//! recebe ofertas de seleção (`wl_data_device.selection`). Aqui tentamos
//! primeiro `ext_data_control_v1`, que não depende de foco; quando o
//! compositor não o oferece, cai no `smithay-clipboard` tradicional.

use std::error::Error;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use rde_platform::clipboard::ExtClipboard;

pub struct Clipboard {
    backend: Backend,
}

enum Backend {
    Ext(ExtClipboard),
    Smithay(Arc<Mutex<smithay_clipboard::Clipboard>>),
}

impl Clipboard {
    /// # Safety
    /// `display` deve ser um `wl_display*` válido durante a vida do clipboard.
    pub unsafe fn connect(display: *mut c_void) -> Self {
        if let Some(ext) = unsafe { ExtClipboard::connect_foreign(display) } {
            return Self {
                backend: Backend::Ext(ext),
            };
        }
        let clipboard = unsafe { smithay_clipboard::Clipboard::new(display.cast()) };
        Self {
            backend: Backend::Smithay(Arc::new(Mutex::new(clipboard))),
        }
    }

    pub fn read(&self) -> Result<String, Box<dyn Error>> {
        match &self.backend {
            Backend::Ext(ext) => ext.read_text().map_err(|err| err.into()),
            Backend::Smithay(clipboard) => Ok(clipboard.lock().unwrap().load()?),
        }
    }

    pub fn read_primary(&self) -> Result<String, Box<dyn Error>> {
        match &self.backend {
            Backend::Ext(ext) => ext.read_primary().map_err(|err| err.into()),
            Backend::Smithay(clipboard) => Ok(clipboard.lock().unwrap().load_primary()?),
        }
    }

    pub fn write(&mut self, data: String) -> Result<(), Box<dyn Error>> {
        match &mut self.backend {
            Backend::Ext(ext) => ext.write_text(data).map_err(|err| err.into()),
            Backend::Smithay(clipboard) => {
                clipboard.lock().unwrap().store(data);
                Ok(())
            }
        }
    }

    pub fn write_primary(&mut self, data: String) -> Result<(), Box<dyn Error>> {
        match &mut self.backend {
            Backend::Ext(ext) => ext.write_primary(data).map_err(|err| err.into()),
            Backend::Smithay(clipboard) => {
                clipboard.lock().unwrap().store_primary(data);
                Ok(())
            }
        }
    }
}
