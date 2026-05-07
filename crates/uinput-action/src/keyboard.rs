use crate::error::Result;

pub struct Keyboard {
    _device: Option<evdev::uinput::VirtualDevice>,
}

impl Keyboard {
    pub fn open() -> Result<Self> {
        Ok(Self { _device: None })
    }

    pub fn type_text(&mut self, _text: &str) -> Result<()> {
        Ok(())
    }

    pub fn key_chord(&mut self, _keys: &[evdev::KeyCode]) -> Result<()> {
        Ok(())
    }
}
