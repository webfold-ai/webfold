use crate::error::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Button {
    Left,
    Right,
    Middle,
}

pub struct Pointer {
    _device: Option<evdev::uinput::VirtualDevice>,
}

impl Pointer {
    pub fn open() -> Result<Self> {
        Ok(Self { _device: None })
    }

    pub fn move_to(&mut self, _x: i32, _y: i32) -> Result<()> {
        Ok(())
    }

    pub fn click(&mut self, _button: Button) -> Result<()> {
        Ok(())
    }

    pub fn click_at(&mut self, x: i32, y: i32, button: Button) -> Result<()> {
        self.move_to(x, y)?;
        self.click(button)
    }
}
