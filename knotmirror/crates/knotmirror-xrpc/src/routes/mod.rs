pub(crate) mod activity;
pub(crate) mod cob;
pub mod git;
pub(crate) mod proxy;
pub(crate) mod reads;

use crate::error::XrpcError;

fn checked_limit(limit: Option<i64>, default: i64, max: i64) -> Result<i64, XrpcError> {
    let limit = limit.unwrap_or(default);
    if !(1..=max).contains(&limit) {
        return Err(XrpcError::InvalidRequest(format!(
            "limit must be between 1 and {max}"
        )));
    }
    Ok(limit)
}

fn parse_offset(cursor: Option<&str>) -> Result<usize, crate::error::XrpcError> {
    cursor
        .map(|cursor| {
            cursor
                .parse::<usize>()
                .map_err(|_| XrpcError::InvalidRequest(format!("invalid cursor {cursor:?}")))
        })
        .transpose()
        .map(|offset| offset.unwrap_or(0))
}
