//! 9-byte framed wire protocol for `herdr-core` (`hc`).
//!
//! Frame layout after `hello { "framed": true }`:
//! `[channel: u32 LE][kind: u8][len: u32 LE][payload: [u8; len]]`

use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const HEADER_LEN: usize = 9;
pub const MAX_PAYLOAD: usize = 16 << 20;
/// Initial stream flow-control credit window (256 KiB).
pub const WINDOW: usize = 256 * 1024;
/// Replenish credit in batches once at least this many bytes are consumed.
pub const CREDIT_THRESHOLD: usize = 32 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FrameKind {
    Data = 0,
    Credit = 1,
    Close = 2,
    Resize = 3,
    Focus = 4,
    Facts = 5,
    AutomaticInput = 6,
    SizeControl = 7,
}

impl FrameKind {
    pub fn from_u8(raw: u8) -> Result<Self, WireError> {
        match raw {
            0 => Ok(Self::Data),
            1 => Ok(Self::Credit),
            2 => Ok(Self::Close),
            3 => Ok(Self::Resize),
            4 => Ok(Self::Focus),
            5 => Ok(Self::Facts),
            6 => Ok(Self::AutomaticInput),
            7 => Ok(Self::SizeControl),
            other => Err(WireError::UnknownKind(other)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SizeControl {
    pub cols: u16,
    pub rows: u16,
    pub leads: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub channel: u32,
    pub kind: FrameKind,
    pub payload: Vec<u8>,
}

#[derive(Debug, thiserror::Error)]
pub enum WireError {
    #[error("frame payload of {0} bytes exceeds max {MAX_PAYLOAD}")]
    PayloadTooLarge(usize),
    #[error("unknown frame kind: {0}")]
    UnknownKind(u8),
    #[error("malformed {0} payload (got {1} bytes)")]
    MalformedPayload(&'static str, usize),
    #[error("io error: {0}")]
    Io(#[from] io::Error),
}

pub fn encode_frame(channel: u32, kind: FrameKind, payload: &[u8]) -> Result<Vec<u8>, WireError> {
    if payload.len() > MAX_PAYLOAD {
        return Err(WireError::PayloadTooLarge(payload.len()));
    }
    let mut out = Vec::with_capacity(HEADER_LEN + payload.len());
    out.extend_from_slice(&channel.to_le_bytes());
    out.push(kind as u8);
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

pub fn decode_header(header: &[u8; HEADER_LEN]) -> Result<(u32, FrameKind, usize), WireError> {
    let channel = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let kind = FrameKind::from_u8(header[4])?;
    let len = u32::from_le_bytes([header[5], header[6], header[7], header[8]]) as usize;
    if len > MAX_PAYLOAD {
        return Err(WireError::PayloadTooLarge(len));
    }
    Ok((channel, kind, len))
}

pub async fn read_frame(reader: &mut (impl AsyncRead + Unpin)) -> Result<Option<Frame>, WireError> {
    let mut header = [0u8; HEADER_LEN];
    match reader.read_exact(&mut header).await {
        Ok(_) => {}
        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(err) => return Err(WireError::Io(err)),
    }
    let (channel, kind, len) = decode_header(&header)?;
    let mut payload = vec![0u8; len];
    if len > 0 {
        reader.read_exact(&mut payload).await?;
    }
    Ok(Some(Frame {
        channel,
        kind,
        payload,
    }))
}

pub async fn write_frame(
    writer: &mut (impl AsyncWrite + Unpin),
    channel: u32,
    kind: FrameKind,
    payload: &[u8],
) -> Result<(), WireError> {
    let bytes = encode_frame(channel, kind, payload)?;
    writer.write_all(&bytes).await?;
    writer.flush().await?;
    Ok(())
}

pub fn encode_credit(bytes: u32) -> [u8; 4] {
    bytes.to_le_bytes()
}

pub fn encode_resize(cols: u16, rows: u16) -> [u8; 4] {
    let [c0, c1] = cols.to_le_bytes();
    let [r0, r1] = rows.to_le_bytes();
    [c0, c1, r0, r1]
}

pub fn decode_resize(payload: &[u8]) -> Result<(u16, u16), WireError> {
    if payload.len() != 4 {
        return Err(WireError::MalformedPayload("RESIZE", payload.len()));
    }
    let cols = u16::from_le_bytes([payload[0], payload[1]]);
    let rows = u16::from_le_bytes([payload[2], payload[3]]);
    Ok((cols, rows))
}

pub fn decode_size_control(payload: &[u8]) -> Result<SizeControl, WireError> {
    if payload.len() != 5 {
        return Err(WireError::MalformedPayload("SIZE_CONTROL", payload.len()));
    }
    let cols = u16::from_le_bytes([payload[0], payload[1]]);
    let rows = u16::from_le_bytes([payload[2], payload[3]]);
    let leads = (payload[4] & 1) != 0;
    Ok(SizeControl { cols, rows, leads })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_frame_encoding() {
        let payload = b"hello world";
        let bytes = encode_frame(7, FrameKind::Data, payload).unwrap();
        assert_eq!(bytes.len(), HEADER_LEN + payload.len());
        let header: [u8; HEADER_LEN] = bytes[..HEADER_LEN].try_into().unwrap();
        let (channel, kind, len) = decode_header(&header).unwrap();
        assert_eq!(channel, 7);
        assert_eq!(kind, FrameKind::Data);
        assert_eq!(len, payload.len());
        assert_eq!(&bytes[HEADER_LEN..], payload);
    }

    #[test]
    fn rejects_oversized_payload_and_unknown_kind() {
        let mut bad_header = [0u8; HEADER_LEN];
        bad_header[4] = 99;
        assert!(matches!(
            decode_header(&bad_header),
            Err(WireError::UnknownKind(99))
        ));

        let mut too_big = [0u8; HEADER_LEN];
        too_big[4] = FrameKind::Data as u8;
        let over = (MAX_PAYLOAD as u32) + 1;
        too_big[5..9].copy_from_slice(&over.to_le_bytes());
        assert!(matches!(
            decode_header(&too_big),
            Err(WireError::PayloadTooLarge(_))
        ));
    }

    #[test]
    fn resize_and_size_control_codecs() {
        let r = encode_resize(120, 40);
        assert_eq!(decode_resize(&r).unwrap(), (120, 40));
        assert!(decode_resize(&[1, 2]).is_err());

        let sc = decode_size_control(&[120u8, 0, 40, 0, 1]).unwrap();
        assert_eq!(
            sc,
            SizeControl {
                cols: 120,
                rows: 40,
                leads: true
            }
        );
        let sc2 = decode_size_control(&[80u8, 0, 24, 0, 0]).unwrap();
        assert!(!sc2.leads);
    }

    #[tokio::test]
    async fn async_read_write_frame() {
        let (mut tx, mut rx) = tokio::io::duplex(256);
        write_frame(&mut tx, 42, FrameKind::Focus, &[1])
            .await
            .unwrap();
        drop(tx);
        let frame = read_frame(&mut rx).await.unwrap().unwrap();
        assert_eq!(frame.channel, 42);
        assert_eq!(frame.kind, FrameKind::Focus);
        assert_eq!(frame.payload, vec![1]);
        assert!(read_frame(&mut rx).await.unwrap().is_none());
    }
}
