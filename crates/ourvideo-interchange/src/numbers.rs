//! The frozen workspace builds serde_json without float_roundtrip. Its fast
//! decimal decoder can move a keyframe by one ULP. Let serde validate JSON,
//! then parse decimal literals from their original spans with Rust's correctly
//! rounded parser. Walk input order because Value maps may sort object keys.
use super::*;

pub(crate) fn parse_json(input: &[u8]) -> Result<V> {
    let mut value: V = serde_json::from_slice(input)?;
    let mut cursor = Cursor { input, offset: 0 };
    cursor.restore(&mut value)?;
    Ok(value)
}

struct Cursor<'a> {
    input: &'a [u8],
    offset: usize,
}
impl Cursor<'_> {
    fn peek(&mut self) -> Result<u8> {
        while let Some(&c) = self.input.get(self.offset) {
            if !c.is_ascii_whitespace() {
                return Ok(c);
            }
            self.offset += 1;
        }
        Err(error("unexpected end of JSON"))
    }
    fn string(&mut self) -> Result<&[u8]> {
        let start = self.offset;
        self.offset += 1;
        while let Some(&c) = self.input.get(self.offset) {
            self.offset += 1;
            match c {
                b'"' => return Ok(&self.input[start..self.offset]),
                b'\\' => self.offset += 1,
                _ => {}
            }
        }
        Err(error("invalid JSON string"))
    }
    fn restore(&mut self, value: &mut V) -> Result<()> {
        match self.peek()? {
            b'{' => {
                self.offset += 1;
                while self.peek()? != b'}' {
                    let key: String = serde_json::from_slice(self.string()?)?;
                    self.peek()?;
                    self.offset += 1;
                    let child = value
                        .get_mut(&key)
                        .ok_or_else(|| error("ambiguous JSON key"))?;
                    self.restore(child)?;
                    if self.peek()? == b',' {
                        self.offset += 1
                    }
                }
                self.offset += 1;
            }
            b'[' => {
                self.offset += 1;
                let mut i = 0;
                while self.peek()? != b']' {
                    self.restore(
                        value
                            .get_mut(i)
                            .ok_or_else(|| error("ambiguous JSON array"))?,
                    )?;
                    i += 1;
                    if self.peek()? == b',' {
                        self.offset += 1
                    }
                }
                self.offset += 1;
            }
            b'"' => {
                self.string()?;
            }
            _ => {
                let start = self.offset;
                while self
                    .input
                    .get(self.offset)
                    .is_some_and(|c| !c.is_ascii_whitespace() && !b",]}".contains(c))
                {
                    self.offset += 1
                }
                if value.is_f64() {
                    let n = std::str::from_utf8(&self.input[start..self.offset])
                        .map_err(error)?
                        .parse::<f64>()
                        .map_err(error)?;
                    *value = V::Number(
                        serde_json::Number::from_f64(n)
                            .ok_or_else(|| error("non-finite decimal"))?,
                    );
                }
            }
        }
        Ok(())
    }
}
