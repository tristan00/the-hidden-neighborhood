use anyhow::{bail, Result};

pub const VARINT_PAYLOAD: u8 = 0x7f;
pub const VARINT_MORE: u8 = 0x80;
pub const VARINT_BITS: u32 = 7;
pub const WIRE_TYPE_BITS: u32 = 3;
pub const WIRE_TYPE_MASK: u64 = 7;
pub const VARINT: u64 = 0;
pub const I64: u64 = 1;
pub const LEN: u64 = 2;
pub const I32: u64 = 5;

pub struct Pb<'a> {
    pub b: &'a [u8],
    pub i: usize,
}

impl<'a> Pb<'a> {
    pub fn varint(&mut self) -> Result<u64> {
        let mut v = 0u64;
        let mut s = 0;
        loop {
            let Some(&c) = self.b.get(self.i) else { bail!("protobuf ends inside a varint") };
            self.i += 1;
            v |= ((c & VARINT_PAYLOAD) as u64) << s;
            if c < VARINT_MORE {
                return Ok(v);
            }
            s += VARINT_BITS;
            if s >= u64::BITS {
                bail!("protobuf varint too long");
            }
        }
    }
    pub fn bytes(&mut self) -> Result<&'a [u8]> {
        let n = self.varint()? as usize;
        let Some(s) = self.b.get(self.i..self.i + n) else { bail!("protobuf field runs past its message") };
        self.i += n;
        Ok(s)
    }
    pub fn fixed(&mut self, n: usize) -> Result<&'a [u8]> {
        let Some(s) = self.b.get(self.i..self.i + n) else { bail!("protobuf fixed field runs past its message") };
        self.i += n;
        Ok(s)
    }
    pub fn more(&self) -> bool {
        self.i < self.b.len()
    }
    pub fn key(&mut self) -> Result<(u64, u64)> {
        let k = self.varint()?;
        Ok((k >> WIRE_TYPE_BITS, k & WIRE_TYPE_MASK))
    }
    pub fn skip(&mut self, wire: u64) -> Result<()> {
        match wire {
            VARINT => {
                self.varint()?;
            }
            I64 => {
                self.fixed(std::mem::size_of::<u64>())?;
            }
            LEN => {
                self.bytes()?;
            }
            I32 => {
                self.fixed(std::mem::size_of::<u32>())?;
            }
            w => bail!("protobuf wire type {w} not supported"),
        }
        Ok(())
    }
}
