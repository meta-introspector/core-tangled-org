use jacquard_common::Bos;
use jacquard_common::deps::fluent_uri::Uri;
use jacquard_common::types::did_doc::DidDocument;
use jacquard_common::types::string::AtprotoStr;
use jacquard_common::types::value::Data;

const KNOT_SERVICE_TYPE: &str = "TangledKnot";

pub(crate) trait DidDocumentExt {
    /// The `tangled_knot` service endpoint, if the document declares one.
    fn knot_endpoint(&self) -> Option<Uri<&str>>;
}

impl<S: Bos<str> + AsRef<str> + Clone> DidDocumentExt for DidDocument<S> {
    fn knot_endpoint(&self) -> Option<Uri<&str>> {
        self.service.as_ref().and_then(|services| {
            services.iter().find_map(|service| {
                if service.r#type.as_ref() != KNOT_SERVICE_TYPE {
                    return None;
                }
                match &service.service_endpoint {
                    Some(Data::String(AtprotoStr::Uri(uri))) => Uri::parse(uri.as_ref()).ok(),
                    Some(Data::String(AtprotoStr::String(raw))) => Uri::parse(raw.as_ref()).ok(),
                    _ => None,
                }
            })
        })
    }
}
