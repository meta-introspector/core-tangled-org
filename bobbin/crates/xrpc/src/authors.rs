use std::time::Duration;

use bobbin_types::ids::owner_did_from_aturi;
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::string::AtUri;

use crate::AppState;

const FILL_WAIT: Duration = Duration::from_secs(2);

/// the opener comes from the cache, `editor` is just the latest writer as a fallback
pub(crate) async fn ticket_author(
    state: &AppState,
    uri: &AtUri<DefaultStr>,
    editor: Option<Did<DefaultStr>>,
) -> Option<Did<DefaultStr>> {
    let authors = &state.ticket_authors;
    if let Some(author) = authors.get(uri) {
        return Some(author);
    }
    let repo = owner_did_from_aturi(uri)?;
    let Some(editor) = editor else {
        return Some(repo);
    };
    // knotmirror 404s unsigned requests on private repos. members get `editor`
    let viewer = state.edges.viewer();
    if !state.private.permits(&repo, viewer.as_ref()) && authors.kick(&repo) {
        authors.wait(&repo, FILL_WAIT).await;
        if let Some(author) = authors.get(uri) {
            return Some(author);
        }
    }
    Some(editor)
}
