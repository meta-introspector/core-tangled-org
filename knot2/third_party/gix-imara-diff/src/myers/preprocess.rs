// Modified for gitoxide from the upstream imara-diff crate.
// Upstream source: git cat-file -p 32d1e45d3df061e6ccba6db7fdce92db29e345d8:src/myers/preprocess.rs

use crate::intern::Token;
use crate::myers::sqrt;

/// Preprocesses token sequences by removing tokens that don't appear in the other sequence.
///
/// This optimization reduces the problem size for the Myers algorithm, improving performance
/// for files with many unique tokens.
pub fn preprocess<'a>(
    whole: (&[Token], &[Token]),
    before: &[Token],
    after: &[Token],
    removed: &'a mut [bool],
    added: &'a mut [bool],
) -> (PreprocessedFile, PreprocessedFile) {
    let (occurrences_before, occurrences_after) = token_occurrences(whole, before, after);
    let file1 = PreprocessedFile::new(&occurrences_before, before, removed);
    let file2 = PreprocessedFile::new(&occurrences_after, after, added);
    (file1, file2)
}

/// Only the middles `file1` and `file2` are classified, against counts and limits from `whole`.
fn token_occurrences(
    whole: (&[Token], &[Token]),
    file1: &[Token],
    file2: &[Token],
) -> (Vec<Occurrences>, Vec<Occurrences>) {
    const MAX_EQLIMIT: u32 = 1024;

    // compute the limit after which tokens are treated as `Occurrences::COMMON`
    let eqlimit1 = sqrt(whole.0.len()).min(MAX_EQLIMIT);
    let eqlimit2 = sqrt(whole.1.len()).min(MAX_EQLIMIT);

    // first collect how often each token occurs in a file
    let count = |file: &[Token]| {
        let mut occurrences = Vec::new();
        for token in file {
            let bucket = token.0 as usize;
            if bucket >= occurrences.len() {
                occurrences.resize(bucket + 1, 0u32);
            }
            occurrences[bucket] += 1;
        }
        occurrences
    };
    let (occurrences1, occurrences2) = (count(whole.0), count(whole.1));

    let classify = |file: &[Token], other: &[u32], eqlimit: u32| -> Vec<_> {
        file.iter()
            .map(|token| {
                let occurrences = *other.get(token.0 as usize).unwrap_or(&0);
                Occurrences::from_occurrences(occurrences, eqlimit)
            })
            .collect()
    };
    (
        classify(file1, &occurrences2, eqlimit1),
        classify(file2, &occurrences1, eqlimit2),
    )
}

/// Categorizes how frequently a token appears in a file.
#[derive(Clone, Copy, Debug)]
enum Occurrences {
    /// Token does not occur in the other file.
    None,
    /// Token occurs at least once in the other file.
    Some,
    /// Token occurs very frequently in the other file (exact threshold depends on file size).
    /// Such tokens are usually empty lines or braces and are often not meaningful to a diff.
    Common,
}

impl Occurrences {
    pub fn from_occurrences(occurrences: u32, eqlimit: u32) -> Occurrences {
        if occurrences == 0 {
            Occurrences::None
        } else if occurrences >= eqlimit {
            Occurrences::Common
        } else {
            Occurrences::Some
        }
    }
}

/// A file after preprocessing has removed unmatched tokens.
#[derive(Debug)]
pub struct PreprocessedFile {
    /// Maps from new token positions to original positions in the unpreprocessed file.
    pub indices: Vec<u32>,
    /// The tokens that remain after preprocessing.
    pub tokens: Vec<Token>,
}

impl PreprocessedFile {
    fn new(token_occurrences: &[Occurrences], tokens: &[Token], changed: &mut [bool]) -> PreprocessedFile {
        let (tokens, indices) = prune_unmatched_tokens(tokens, token_occurrences, changed);
        PreprocessedFile { indices, tokens }
    }
}

fn prune_unmatched_tokens(
    file: &[Token],
    token_status: &[Occurrences],
    changed: &mut [bool],
) -> (Vec<Token>, Vec<u32>) {
    assert_eq!(token_status.len(), file.len());
    file.iter()
        .zip(token_status)
        .enumerate()
        .filter_map(|(i, (&token, &status))| {
            let prune = match status {
                Occurrences::None => true,
                Occurrences::Some => false,
                Occurrences::Common => should_prune_common_line(token_status, i),
            };
            if prune {
                changed[i] = true;
                None
            } else {
                Some((token, i as u32))
            }
        })
        .unzip()
}

// TODO do not unnecessarily rescan lines
fn should_prune_common_line(token_status: &[Occurrences], pos: usize) -> bool {
    const WINDOW_SIZE: usize = 100;

    // like git's `xdl_clean_mmatch()`, both runs count the line itself as common
    let mut unmatched_before = 0;
    let mut common_before = 1;

    let start = pos.saturating_sub(WINDOW_SIZE);
    for status in token_status[start..pos].iter().rev() {
        match status {
            Occurrences::None => {
                unmatched_before += 1;
            }
            Occurrences::Common => {
                common_before += 1;
            }
            Occurrences::Some => break,
        }
    }

    if unmatched_before == 0 {
        return false;
    }

    let end = token_status.len().min(pos + 1 + WINDOW_SIZE);
    let mut unmatched_after = 0;
    let mut common_after = 1;
    for status in token_status[pos + 1..end].iter() {
        match status {
            Occurrences::None => {
                unmatched_after += 1;
            }
            Occurrences::Common => {
                common_after += 1;
            }
            Occurrences::Some => break,
        }
    }

    if unmatched_after == 0 {
        return false;
    }

    let common = common_before + common_after;
    let unmatched = unmatched_before + unmatched_after;

    unmatched > 3 * common
}

#[cfg(test)]
mod tests {
    use super::{Occurrences, should_prune_common_line, token_occurrences};
    use crate::intern::Token;

    #[test]
    fn common_line_pruning_ignores_distant_context() {
        let mut token_status = vec![Occurrences::Some; 700];
        token_status[100..400].fill(Occurrences::None);
        token_status[400..450].fill(Occurrences::None);
        token_status[450..500].fill(Occurrences::Common);
        token_status[500..550].fill(Occurrences::Common);
        token_status[550..600].fill(Occurrences::None);

        assert!(
            !should_prune_common_line(&token_status, 500),
            "only the last 100 items before the current line should contribute to the backward scan"
        );
    }

    #[test]
    fn occurrences_count_the_whole_files() {
        let (x, z) = (Token(0), Token(1));
        let whole1 = vec![x; 9];
        let mut whole2 = vec![x; 8];
        whole2.push(z);
        let (occurrences1, _) = token_occurrences((&whole1, &whole2), &whole1[8..], &whole2[8..]);
        assert!(matches!(occurrences1[0], Occurrences::Common));
    }

    #[test]
    fn a_common_line_is_pruned_past_three_unmatched_per_common_counting_itself_in_both_runs() {
        let (none, common) = (Occurrences::None, Occurrences::Common);
        let status = [none, none, none, common, none, none, none];
        assert!(!should_prune_common_line(&status, 3));
        let status = [none, none, none, common, none, none, none, none];
        assert!(should_prune_common_line(&status, 3));
    }

    #[test]
    fn the_run_after_a_common_line_covers_the_next_100_lines() {
        let mut status = vec![Occurrences::Some; 240];
        let pos = 100;
        status[pos - 35..pos - 32].fill(Occurrences::None);
        status[pos - 32..=pos].fill(Occurrences::Common);
        status[pos + 1..=pos + 100].fill(Occurrences::None);
        assert!(should_prune_common_line(&status, pos));

        status[pos - 35] = Occurrences::Some;
        status[pos + 101] = Occurrences::None;
        assert!(!should_prune_common_line(&status, pos));
    }
}
