//! Bounded newline framing for ACP v1 over stdio.

use std::io::{self, BufRead};

const MAX_FRAME: usize = 1024 * 1024;

pub(super) fn read_frame(reader: &mut impl BufRead) -> io::Result<serde_json::Value> {
    let mut frame = Vec::new();
    loop {
        let chunk = reader.fill_buf()?;
        if chunk.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "ACP stream ended before a complete frame",
            ));
        }
        let newline = chunk.iter().position(|byte| *byte == b'\n');
        let count = newline.unwrap_or(chunk.len());
        if count > MAX_FRAME - frame.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "ACP frame exceeds the size limit",
            ));
        }
        frame.extend(chunk.iter().take(count).copied());
        reader.consume(count + usize::from(newline.is_some()));
        if newline.is_some() {
            return serde_json::from_slice(&frame).map_err(|_parse_error| {
                io::Error::new(io::ErrorKind::InvalidData, "invalid ACP JSON frame")
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_frames() {
        let mut input = &b"{}\n[]\ninvalid\n{}"[..];
        assert_eq!(read_frame(&mut input).unwrap(), serde_json::json!({}));
        assert_eq!(read_frame(&mut input).unwrap(), serde_json::json!([]));
        assert_eq!(
            read_frame(&mut input).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            read_frame(&mut input).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        let oversized = vec![b' '; MAX_FRAME + 1];
        assert_eq!(
            read_frame(&mut oversized.as_slice()).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
}
