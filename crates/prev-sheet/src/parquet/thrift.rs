//! Thrift's compact encoding, as far as Parquet uses it.

/// How deep structures may lie in each other when they are skipped.
const MAX_DEPTH: u8 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fault {
    /// The bytes end inside the structure. More of the file may help.
    Short,
    Bad,
}

type Result<T> = std::result::Result<T, Fault>;

pub(super) const TRUE: u8 = 1;
pub(super) const BINARY: u8 = 8;
pub(super) const LIST: u8 = 9;
pub(super) const STRUCT: u8 = 12;

#[derive(Debug, Clone, Copy)]
pub(super) struct Reader<'a> {
    data: &'a [u8],
    pub at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    pub fn byte(&mut self) -> Result<u8> {
        let byte = *self.data.get(self.at).ok_or(Fault::Short)?;
        self.at += 1;
        Ok(byte)
    }

    pub fn varint(&mut self) -> Result<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = self.byte()?;
            value |= u64::from(byte & 0x7F) << shift;
            if byte < 0x80 {
                return Ok(value);
            }
        }
        Err(Fault::Bad)
    }

    pub fn int(&mut self) -> Result<i64> {
        let raw = self.varint()?;
        Ok((raw >> 1) as i64 ^ -((raw & 1) as i64))
    }

    /// A count, size or place, which cannot be below 0.
    pub fn size(&mut self) -> Result<u64> {
        u64::try_from(self.int()?).map_err(|_| Fault::Bad)
    }

    pub fn binary(&mut self) -> Result<&'a [u8]> {
        let len = usize::try_from(self.varint()?).map_err(|_| Fault::Bad)?;
        let end = self.at.checked_add(len).ok_or(Fault::Bad)?;
        let bytes = self.data.get(self.at..end).ok_or(Fault::Short)?;
        self.at = end;
        Ok(bytes)
    }

    pub fn text(&mut self) -> Result<String> {
        Ok(String::from_utf8_lossy(self.binary()?).into_owned())
    }

    /// The next field of a structure as its number and type. `last` is the
    /// number before it, 0 at the start.
    pub fn field(&mut self, last: &mut i16) -> Result<Option<(i16, u8)>> {
        let head = self.byte()?;
        if head == 0 {
            return Ok(None);
        }
        let id = match head >> 4 {
            0 => i16::try_from(self.int()?).map_err(|_| Fault::Bad)?,
            step => last.checked_add(i16::from(step)).ok_or(Fault::Bad)?,
        };
        *last = id;
        Ok(Some((id, head & 0x0F)))
    }

    /// The type and number of what a list holds.
    pub fn list(&mut self) -> Result<(u8, usize)> {
        let head = self.byte()?;
        let count = match head >> 4 {
            15 => usize::try_from(self.varint()?).map_err(|_| Fault::Bad)?,
            few => usize::from(few),
        };
        Ok((head & 0x0F, count))
    }

    /// How many structures the list of this type holds.
    pub fn structs(&mut self, kind: u8) -> Result<usize> {
        if kind != LIST {
            return Err(Fault::Bad);
        }
        match self.list()? {
            (STRUCT, count) => Ok(count),
            (_, 0) => Ok(0),
            _ => Err(Fault::Bad),
        }
    }

    pub fn skip(&mut self, kind: u8) -> Result<()> {
        self.skip_at(kind, 0)
    }

    fn skip_at(&mut self, kind: u8, depth: u8) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(Fault::Bad);
        }
        match kind {
            1 | 2 => {}
            3 => {
                self.byte()?;
            }
            4..=6 => {
                self.varint()?;
            }
            7 => {
                if self.data.len() - self.at < 8 {
                    return Err(Fault::Short);
                }
                self.at += 8;
            }
            BINARY => {
                self.binary()?;
            }
            LIST | 10 => {
                let (kind, count) = self.list()?;
                for _ in 0..count {
                    self.skip_item(kind, depth + 1)?;
                }
            }
            11 => {
                let count = self.varint()?;
                if count > 0 {
                    let kinds = self.byte()?;
                    for _ in 0..count {
                        self.skip_item(kinds >> 4, depth + 1)?;
                        self.skip_item(kinds & 0x0F, depth + 1)?;
                    }
                }
            }
            STRUCT => {
                let mut last = 0;
                while let Some((_, kind)) = self.field(&mut last)? {
                    self.skip_at(kind, depth + 1)?;
                }
            }
            _ => return Err(Fault::Bad),
        }
        Ok(())
    }

    /// Truth values take a byte in a list and none as a field, so every item
    /// takes a byte or more and a false count ends at the end of the data.
    fn skip_item(&mut self, kind: u8, depth: u8) -> Result<()> {
        if matches!(kind, 1 | 2) {
            self.byte().map(|_| ())
        } else {
            self.skip_at(kind, depth)
        }
    }
}
