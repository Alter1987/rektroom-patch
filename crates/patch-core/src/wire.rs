//! The screen-share byte-array encoding: an `i32` count, one element-type byte, then the bytes.
//! The DLL checks the client's own encoding of the first frame against [`matches`] before it starts
//! writing frames in bulk with [`write`].

/// The client's `FastBufferWriter` handle (measured on 20260323.14).
#[repr(C)]
#[derive(Debug)]
pub struct WriterHandle {
    pub buffer: *mut u8,
    pub position: i32,
    pub length: i32,
    pub capacity: i32,
    pub max_capacity: i32,
}

/// The encoded size of `length` bytes, or -1 above 4 MiB.
pub fn payload_size(length: u64) -> i32 {
    if length <= 4 * 1024 * 1024 {
        length as i32 + 5
    } else {
        -1
    }
}

/// Whether `wire` is exactly the encoding of `bytes`.
pub fn matches(wire: &[u8], bytes: &[u8]) -> bool {
    wire.len() as i64 == payload_size(bytes.len() as u64) as i64
        && i32::from_le_bytes([wire[0], wire[1], wire[2], wire[3]]) as usize == bytes.len()
        && &wire[5..] == bytes
}

/// Appends the encoding of `bytes` with element-type `code` at the writer's position, if it fits in
/// the writer's capacity.
///
/// # Safety
/// `writer.buffer` must be valid for `writer.capacity` bytes.
pub unsafe fn write(writer: &mut WriterHandle, bytes: &[u8], code: u8) -> bool {
    let size = payload_size(bytes.len() as u64);
    if writer.buffer.is_null() || size < 0 || writer.position < 0 || writer.position > writer.capacity || size > writer.capacity - writer.position {
        return false;
    }
    let destination = writer.buffer.add(writer.position as usize);
    std::ptr::copy_nonoverlapping((bytes.len() as i32).to_le_bytes().as_ptr(), destination, 4);
    *destination.add(4) = code;
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), destination.add(5), bytes.len());
    writer.position += size;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_and_checks() {
        assert_eq!((payload_size(0), payload_size(3), payload_size(4 << 20), payload_size((4 << 20) + 1)), (5, 8, (4 << 20) + 5, -1));
        let mut buffer = vec![0xAAu8; 16];
        let mut w = WriterHandle { buffer: buffer.as_mut_ptr(), position: 2, length: 0, capacity: 10, max_capacity: 10 };
        assert!(unsafe { write(&mut w, b"abc", 7) });
        assert_eq!(w.position, 10);
        assert_eq!(&buffer[..11], &[0xAA, 0xAA, 3, 0, 0, 0, 7, b'a', b'b', b'c', 0xAA]);
        assert!(matches(&buffer[2..10], b"abc") && !matches(&buffer[2..10], b"abd") && !matches(&buffer[2..9], b"abc"));
        let mut w = WriterHandle { buffer: buffer.as_mut_ptr(), position: 10, length: 0, capacity: 12, max_capacity: 12 };
        assert!(!unsafe { write(&mut w, b"abc", 7) }, "doesn't fit");
        assert_eq!(w.position, 10);
    }
}
