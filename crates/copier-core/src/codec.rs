//! Wire framing for the Open API TCP endpoint: every frame is a 4-byte
//! big-endian length followed by a serialized `ProtoMessage`.

use bytes::BytesMut;
use prost::Message;
use tokio_util::codec::{Decoder, Encoder, LengthDelimitedCodec};

use crate::error::Error;
use crate::proto::ProtoMessage;

/// Largest frame accepted from the server. Symbol lists can be large, but
/// nothing legitimate comes close to this.
pub const MAX_FRAME_LEN: usize = 16 * 1024 * 1024;

/// Encodes and decodes `ProtoMessage` envelopes on a byte stream.
#[derive(Debug)]
pub struct OpenApiCodec {
    inner: LengthDelimitedCodec,
}

impl Default for OpenApiCodec {
    fn default() -> Self {
        Self {
            inner: LengthDelimitedCodec::builder()
                .big_endian()
                .length_field_length(4)
                .max_frame_length(MAX_FRAME_LEN)
                .new_codec(),
        }
    }
}

impl Decoder for OpenApiCodec {
    type Item = ProtoMessage;
    type Error = Error;

    fn decode(&mut self, src: &mut BytesMut) -> Result<Option<Self::Item>, Self::Error> {
        match self.inner.decode(src)? {
            Some(frame) => Ok(Some(ProtoMessage::decode(frame)?)),
            None => Ok(None),
        }
    }
}

impl Encoder<ProtoMessage> for OpenApiCodec {
    type Error = Error;

    fn encode(&mut self, item: ProtoMessage, dst: &mut BytesMut) -> Result<(), Self::Error> {
        self.inner.encode(bytes::Bytes::from(item.encode_to_vec()), dst)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messages::envelope;
    use crate::proto;

    #[test]
    fn frames_are_length_prefixed_big_endian() {
        let env = envelope(&proto::ProtoHeartbeatEvent::default(), None);
        let body = env.encode_to_vec();
        let mut buf = BytesMut::new();
        OpenApiCodec::default().encode(env, &mut buf).unwrap();
        assert_eq!(&buf[..4], &(body.len() as u32).to_be_bytes());
        assert_eq!(&buf[4..], &body[..]);
    }

    #[test]
    fn decodes_partial_and_multiple_frames() {
        let mut codec = OpenApiCodec::default();
        let mut wire = BytesMut::new();
        let a = envelope(&proto::ProtoOaVersionReq::default(), Some("a".into()));
        let b = envelope(&proto::ProtoOaTraderReq { ctid_trader_account_id: 9, ..Default::default() }, Some("b".into()));
        codec.encode(a.clone(), &mut wire).unwrap();
        codec.encode(b.clone(), &mut wire).unwrap();

        // Feed byte by byte to make sure partial frames are buffered correctly.
        let mut rx = BytesMut::new();
        let mut out = Vec::new();
        for byte in wire.iter() {
            rx.extend_from_slice(&[*byte]);
            while let Some(msg) = codec.decode(&mut rx).unwrap() {
                out.push(msg);
            }
        }
        assert_eq!(out, vec![a, b]);
    }

    #[test]
    fn rejects_oversized_frames() {
        let mut codec = OpenApiCodec::default();
        let mut buf = BytesMut::new();
        buf.extend_from_slice(&((MAX_FRAME_LEN as u32) + 1).to_be_bytes());
        assert!(codec.decode(&mut buf).is_err());
    }
}
