//! Shared original-text coordinate conversions for a batch of findings.
use crate::{Error, Result};

const STRIDE: u32 = 64;

pub struct OffsetIndex<'a> {
    text: &'a str,
    checkpoints: Vec<(u32, u32)>,
}

impl<'a> OffsetIndex<'a> {
    pub fn new(text: &'a str) -> Result<Self> {
        u32::try_from(text.len())
            .map_err(|_| Error::InvalidInput("text exceeds offset index limit".into()))?;
        let mut checkpoints = Vec::new();
        if !text.is_ascii() {
            checkpoints.reserve(text.len() / STRIDE as usize + 1);
            checkpoints.push((0, 0));
            let mut units = 0u32;
            let mut checkpoint = 0;
            for (byte, ch) in text.char_indices() {
                let byte = byte as u32;
                if byte - checkpoint >= STRIDE {
                    checkpoints.push((byte, units));
                    checkpoint = byte;
                }
                units += ch.len_utf16() as u32;
            }
        }
        Ok(Self { text, checkpoints })
    }

    pub fn text(&self) -> &'a str {
        self.text
    }

    pub fn utf16(&self, byte: usize) -> Option<u32> {
        if !self.text.is_char_boundary(byte) {
            return None;
        }
        if self.checkpoints.is_empty() {
            return Some(byte as u32);
        }
        let i = self.checkpoints.partition_point(|p| p.0 <= byte as u32) - 1;
        let (base, units) = self.checkpoints[i];
        Some(units + self.text[base as usize..byte].encode_utf16().count() as u32)
    }

    pub fn byte(&self, utf16: u32) -> Option<usize> {
        if utf16 as usize > self.text.len() {
            return None;
        }
        if self.checkpoints.is_empty() {
            return Some(utf16 as usize);
        }
        let i = self.checkpoints.partition_point(|p| p.1 <= utf16) - 1;
        let (base, mut units) = self.checkpoints[i];
        for (offset, ch) in self.text[base as usize..].char_indices() {
            if units == utf16 {
                return Some(base as usize + offset);
            }
            if units > utf16 {
                return None;
            }
            units += ch.len_utf16() as u32;
        }
        (units == utf16).then_some(self.text.len())
    }
}
