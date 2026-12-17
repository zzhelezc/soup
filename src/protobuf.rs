//! Just enough of the protobuf wire format to write a Core ML model.

#[derive(Debug, Default, Clone)]
pub struct Message {
    bytes: Vec<u8>,
}

const VARINT: u32 = 0;
const LENGTH_DELIMITED: u32 = 2;

impl Message {
    pub fn new() -> Message {
        Message::default()
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    pub fn varint(&mut self, field: u32, value: u64) -> &mut Message {
        self.key(field, VARINT);
        self.raw_varint(value);
        self
    }

    pub fn bool(&mut self, field: u32, value: bool) -> &mut Message {
        self.varint(field, u64::from(value))
    }

    pub fn string(&mut self, field: u32, value: &str) -> &mut Message {
        self.length_delimited(field, value.as_bytes())
    }

    pub fn message(&mut self, field: u32, message: &Message) -> &mut Message {
        self.length_delimited(field, &message.bytes)
    }

    /// A repeated float field, packed as proto3 does by default.
    pub fn packed_floats(&mut self, field: u32, values: &[f32]) -> &mut Message {
        let bytes: Vec<u8> = values.iter().flat_map(|value| value.to_le_bytes()).collect();
        self.length_delimited(field, &bytes)
    }

    /// A repeated integer field (uint64 or non-negative int64), packed.
    pub fn packed_varints(&mut self, field: u32, values: &[u64]) -> &mut Message {
        let mut packed = Message::new();
        for &value in values {
            packed.raw_varint(value);
        }
        self.length_delimited(field, &packed.bytes)
    }

    fn length_delimited(&mut self, field: u32, bytes: &[u8]) -> &mut Message {
        self.key(field, LENGTH_DELIMITED);
        self.raw_varint(bytes.len() as u64);
        self.bytes.extend_from_slice(bytes);
        self
    }

    fn key(&mut self, field: u32, wire_type: u32) {
        self.raw_varint(u64::from(field << 3 | wire_type));
    }

    fn raw_varint(&mut self, mut value: u64) {
        while value >= 0x80 {
            self.bytes.push((value as u8 & 0x7F) | 0x80);
            value >>= 7;
        }
        self.bytes.push(value as u8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varint_matches_the_protobuf_documentation() {
        // The protobuf encoding guide encodes field 1 = 150 as 08 96 01.
        let mut message = Message::new();
        message.varint(1, 150);
        assert_eq!(message.into_bytes(), [0x08, 0x96, 0x01]);
    }

    #[test]
    fn string_matches_the_protobuf_documentation() {
        // Field 2 = "testing" is 12 07 followed by the bytes.
        let mut message = Message::new();
        message.string(2, "testing");
        assert_eq!(message.into_bytes(), b"\x12\x07testing");
    }
}
