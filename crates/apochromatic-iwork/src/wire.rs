//! Protobuf messages as they lie in the file, looked through when a field is
//! wanted. Nothing is copied, and what cannot be read is as if it were not
//! there.

/// A message.
#[derive(Debug, Clone, Copy, Default)]
pub struct Msg<'a>(pub &'a [u8]);

#[derive(Debug, Clone, Copy)]
pub enum Value<'a> {
    Int(u64),
    Double([u8; 8]),
    Float([u8; 4]),
    Bytes(&'a [u8]),
}

pub fn varint(data: &mut &[u8]) -> Option<u64> {
    let mut value = 0u64;
    for shift in 0..10 {
        let (&byte, rest) = data.split_first()?;
        *data = rest;
        value |= u64::from(byte & 0x7f) << (7 * shift);
        if byte < 0x80 {
            return Some(value);
        }
    }
    None
}

pub struct Fields<'a>(&'a [u8]);

fn field<'a>(data: &mut &'a [u8]) -> Option<(u32, Value<'a>)> {
    let key = varint(data)?;
    let number = u32::try_from(key >> 3).ok().filter(|n| *n > 0)?;
    let value = match key & 7 {
        0 => Value::Int(varint(data)?),
        1 => {
            let (value, rest) = data.split_first_chunk::<8>()?;
            *data = rest;
            Value::Double(*value)
        }
        2 => {
            let length = usize::try_from(varint(data)?).ok()?;
            let (value, rest) = data.split_at_checked(length)?;
            *data = rest;
            Value::Bytes(value)
        }
        5 => {
            let (value, rest) = data.split_first_chunk::<4>()?;
            *data = rest;
            Value::Float(*value)
        }
        _ => return None,
    };
    Some((number, value))
}

impl<'a> Iterator for Fields<'a> {
    type Item = (u32, Value<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        if self.0.is_empty() {
            return None;
        }
        let found = field(&mut self.0);
        if found.is_none() {
            self.0 = &[];
        }
        found
    }
}

impl<'a> Msg<'a> {
    pub fn fields(self) -> Fields<'a> {
        Fields(self.0)
    }

    pub fn is_empty(self) -> bool {
        self.0.is_empty()
    }

    fn values(self, number: u32) -> impl Iterator<Item = Value<'a>> {
        self.fields()
            .filter(move |(n, _)| *n == number)
            .map(|(_, value)| value)
    }

    /// The last value counts, as protobuf has it.
    fn value(self, number: u32) -> Option<Value<'a>> {
        self.values(number).last()
    }

    pub fn int(self, number: u32) -> Option<u64> {
        match self.value(number)? {
            Value::Int(value) => Some(value),
            _ => None,
        }
    }

    pub fn small(self, number: u32) -> Option<u32> {
        self.int(number).and_then(|value| u32::try_from(value).ok())
    }

    pub fn flag(self, number: u32) -> Option<bool> {
        self.int(number).map(|value| value != 0)
    }

    /// A `float` or a `double`; not a number is as good as absent.
    pub fn float(self, number: u32) -> Option<f32> {
        self.double(number)
            .map(|value| value as f32)
            .filter(|value| value.is_finite())
    }

    pub fn double(self, number: u32) -> Option<f64> {
        let value = match self.value(number)? {
            Value::Double(bytes) => f64::from_le_bytes(bytes),
            Value::Float(bytes) => f64::from(f32::from_le_bytes(bytes)),
            _ => return None,
        };
        value.is_finite().then_some(value)
    }

    pub fn bytes(self, number: u32) -> Option<&'a [u8]> {
        match self.value(number)? {
            Value::Bytes(bytes) => Some(bytes),
            _ => None,
        }
    }

    pub fn text(self, number: u32) -> Option<&'a str> {
        std::str::from_utf8(self.bytes(number)?).ok()
    }

    pub fn get(self, number: u32) -> Option<Msg<'a>> {
        self.bytes(number).map(Msg)
    }

    /// The message in a field, empty if there is none.
    pub fn msg(self, number: u32) -> Msg<'a> {
        self.get(number).unwrap_or_default()
    }

    /// Down a path of nested messages.
    pub fn at(self, path: &[u32]) -> Msg<'a> {
        path.iter().fold(self, |msg, number| msg.msg(*number))
    }

    pub fn all(self, number: u32) -> impl Iterator<Item = Msg<'a>> {
        self.values(number).filter_map(|value| match value {
            Value::Bytes(bytes) => Some(Msg(bytes)),
            _ => None,
        })
    }

    pub fn texts(self, number: u32) -> impl Iterator<Item = &'a str> {
        self.all(number)
            .filter_map(|msg| std::str::from_utf8(msg.0).ok())
    }

    /// Repeated integers, packed or not.
    pub fn ints(self, number: u32) -> Vec<u64> {
        let mut out = Vec::new();
        for value in self.values(number) {
            match value {
                Value::Int(value) => out.push(value),
                Value::Bytes(mut packed) => {
                    while let Some(value) = varint(&mut packed) {
                        out.push(value);
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// Repeated floats, packed or not.
    pub fn floats(self, number: u32) -> Vec<f32> {
        let mut out = Vec::new();
        for value in self.values(number) {
            match value {
                Value::Float(bytes) => out.push(f32::from_le_bytes(bytes)),
                Value::Double(bytes) => out.push(f64::from_le_bytes(bytes) as f32),
                Value::Bytes(packed) => {
                    let floats = packed.as_chunks::<4>().0;
                    out.extend(floats.iter().map(|bytes| f32::from_le_bytes(*bytes)));
                }
                Value::Int(_) => {}
            }
        }
        out
    }

    /// The object a reference in a field names.
    pub fn id(self, number: u32) -> Option<u64> {
        self.get(number)?.int(1).filter(|id| *id != 0)
    }

    pub fn ids(self, number: u32) -> impl Iterator<Item = u64> {
        self.all(number)
            .filter_map(|msg| msg.int(1))
            .filter(|id| *id != 0)
    }
}

/// Builds messages for tests.
#[cfg(test)]
#[derive(Default, Clone)]
pub struct Make(pub Vec<u8>);

#[cfg(test)]
impl Make {
    pub fn raw(&mut self, mut value: u64) {
        while value >= 0x80 {
            self.0.push(value as u8 | 0x80);
            value >>= 7;
        }
        self.0.push(value as u8);
    }

    pub fn int(mut self, number: u32, value: u64) -> Self {
        self.raw(u64::from(number) << 3);
        self.raw(value);
        self
    }

    pub fn float(mut self, number: u32, value: f32) -> Self {
        self.raw(u64::from(number) << 3 | 5);
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn bytes(mut self, number: u32, value: impl AsRef<[u8]>) -> Self {
        self.raw(u64::from(number) << 3 | 2);
        self.raw(value.as_ref().len() as u64);
        self.0.extend_from_slice(value.as_ref());
        self
    }

    pub fn msg(self, number: u32, value: Make) -> Self {
        self.bytes(number, value.0)
    }

    pub fn id(self, number: u32, id: u64) -> Self {
        self.msg(number, Make::default().int(1, id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_are_found_by_number() {
        let made = Make::default()
            .int(1, 300)
            .float(2, 1.5)
            .bytes(3, "abc")
            .id(4, 7)
            .id(4, 8)
            .bytes(5, [1, 0x80, 2]);
        let msg = Msg(&made.0);
        assert_eq!(msg.int(1), Some(300));
        assert_eq!(msg.float(2), Some(1.5));
        assert_eq!(msg.text(3), Some("abc"));
        assert_eq!(msg.ids(4).collect::<Vec<_>>(), [7, 8]);
        assert_eq!(msg.ints(5), [1, 256]);
        assert_eq!(msg.int(3), None);
        assert_eq!(msg.at(&[4, 9]).int(1), None);
    }

    #[test]
    fn a_length_past_the_end_ends_the_message() {
        let msg = Msg(&[8, 5, 18, 0xff, 0xff, 0xff, 0xff, 0x0f, 1]);
        assert_eq!(msg.fields().count(), 1);
        assert_eq!(Msg(&[0xff; 30]).fields().count(), 0);
    }
}
