//! dag-cbor framing for `com.atproto.label.subscribeLabels`

use std::convert::Infallible;

use bobbin_types::com_atproto::label::Label;
use bobbin_types::com_atproto::label::subscribe_labels::{
    Info, SubscribeLabelsError, SubscribeLabelsMessage,
};
use jacquard_common::DefaultStr;
use jacquard_common::error::DecodeError;
use serde::Deserialize;
use thiserror::Error;

const ERROR_OP: i64 = -1;

#[derive(Debug)]
pub(super) enum LabelEvent {
    Labels { seq: i64, labels: Vec<Label> },
    Info(Info),
    Error(SubscribeLabelsError),
    Unknown(String),
}

#[derive(Debug, Error)]
pub enum FrameError {
    #[error("decode labeler frame header: {0}")]
    Header(#[from] serde_ipld_dagcbor::DecodeError<std::io::Error>),
    #[error("decode labeler frame: {0}")]
    Message(#[from] DecodeError),
    #[error("decode labeler error frame: {0}")]
    ErrorBody(#[from] serde_ipld_dagcbor::DecodeError<Infallible>),
}

#[derive(Deserialize)]
struct OpHeader {
    op: i64,
}

pub(super) fn decode(bytes: &[u8]) -> Result<LabelEvent, FrameError> {
    let mut body = bytes;
    let header: OpHeader = serde_ipld_dagcbor::de::from_reader_once(&mut body)?;
    if header.op == ERROR_OP {
        return Ok(LabelEvent::Error(serde_ipld_dagcbor::from_slice(body)?));
    }
    match SubscribeLabelsMessage::<DefaultStr>::decode_framed(bytes) {
        Ok(SubscribeLabelsMessage::Labels(labels)) => {
            let labels = *labels;
            Ok(LabelEvent::Labels {
                seq: labels.seq,
                labels: labels.labels,
            })
        }
        Ok(SubscribeLabelsMessage::Info(info)) => Ok(LabelEvent::Info(*info)),
        Ok(_) => Ok(LabelEvent::Unknown("open union member".to_owned())),
        Err(DecodeError::UnknownEventType(t)) => Ok(LabelEvent::Unknown(t.to_string())),
        Err(err) => Err(err.into()),
    }
}
