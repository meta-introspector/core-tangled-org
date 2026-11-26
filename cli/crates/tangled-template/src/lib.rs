mod compile;
mod docs;
mod render;
mod types;
mod value;

pub use compile::{Engine, Error, Source, Template, Usage, ago};
pub use docs::{FUNCTIONS, METHODS};
pub use jj_dsl::template_parser::{TemplateParseError, TemplateParseErrorKind};
pub use render::{Options, Palette, StyleSpec, StyleTable, parse_color, parse_rgb, render};
pub use types::{Field, ObjectType, Schema, Type};
pub use value::{CommitId, Object, Piece, ShortestIdPrefix, Span, Styled, Value};

#[cfg(test)]
mod tests;
