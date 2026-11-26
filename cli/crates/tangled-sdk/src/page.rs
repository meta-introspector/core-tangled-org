use std::fmt;
use std::sync::Arc;

use crate::client::Tangled;
use crate::error::Result;

type Fetch<T> = dyn for<'c> Fn(&'c Tangled, String) -> futures::future::BoxFuture<'c, Result<Page<T>>>
    + Send
    + Sync;

/// One page of results, and the way to get the next page.
///
/// A list builder returns the first page from `send()`. Use
/// [`Tangled::get_page`] for the next page, or
/// [`into_stream`](Page::into_stream) for a stream that gets each page when
/// you read past the end of the one before. The SDK has no call that gets
/// all pages at once.
///
/// ```no_run
/// # async fn run() -> tangled::Result<()> {
/// let tangled = tangled::instance();
/// let core = tangled.resolve_repo("tangled.org", "core").await?;
///
/// for issue in tangled.repo(core).issues().list().send().await? {
///     println!("{}", issue.title());
/// }
/// # Ok(())
/// # }
/// ```
#[non_exhaustive]
#[derive(serde::Serialize)]
pub struct Page<T> {
    /// The items on this page.
    pub items: Vec<T>,
    /// The cursor of the next page. `None` on the last page.
    pub cursor: Option<String>,
    /// The number of items on all pages, if the server sent it.
    pub total: Option<u64>,
    #[serde(skip)]
    next: Option<Arc<Fetch<T>>>,
}

impl<T> Clone for Page<T>
where
    T: Clone,
{
    fn clone(&self) -> Self {
        Self {
            items: self.items.clone(),
            cursor: self.cursor.clone(),
            total: self.total,
            next: self.next.clone(),
        }
    }
}

impl<T: fmt::Debug> fmt::Debug for Page<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Page")
            .field("items", &self.items)
            .field("cursor", &self.cursor)
            .field("total", &self.total)
            .finish()
    }
}

impl<T> Page<T> {
    /// Makes a page with no next page.
    pub fn new(items: Vec<T>) -> Self {
        Self {
            items,
            cursor: None,
            total: None,
            next: None,
        }
    }

    pub(crate) fn with_next<F>(
        items: Vec<T>,
        cursor: Option<String>,
        total: Option<u64>,
        fetch: F,
    ) -> Self
    where
        F: for<'c> Fn(&'c Tangled, String) -> futures::future::BoxFuture<'c, Result<Page<T>>>
            + Send
            + Sync
            + 'static,
    {
        let next = (cursor.is_some() && !items.is_empty()).then(|| fetcher(fetch));
        Self {
            items,
            cursor,
            total,
            next,
        }
    }

    /// Returns the items, and leaves this page with no items.
    pub fn take_items(&mut self) -> Vec<T> {
        std::mem::take(&mut self.items)
    }

    /// Returns `true` if there is a next page.
    pub fn has_next(&self) -> bool {
        self.next.is_some()
    }

    pub(crate) async fn next_page(&self, client: &Tangled) -> Result<Option<Page<T>>> {
        match (&self.next, &self.cursor) {
            (Some(fetch), Some(cursor)) => fetch(client, cursor.clone()).await.map(Some),
            _ => Ok(None),
        }
    }

    /// Changes each item with `f`, and keeps the way to get the next page.
    pub fn map<U, F>(self, f: F) -> Page<U>
    where
        T: 'static,
        U: 'static,
        F: Fn(T) -> U + Clone + Send + Sync + 'static,
    {
        let items = self.items.into_iter().map(f.clone()).collect();
        let next = self.next.map(|fetch| {
            fetcher(move |client: &Tangled, cursor: String| {
                let fetch = Arc::clone(&fetch);
                let f = f.clone();
                Box::pin(async move { Ok(fetch(client, cursor).await?.map(f)) })
            })
        });
        Page {
            items,
            cursor: self.cursor,
            total: self.total,
            next,
        }
    }

    /// Turns the page into a stream of all items, on this page and the pages
    /// after it.
    ///
    /// The stream gets the next page when you read past the end of the
    /// current page.
    ///
    /// ```no_run
    /// use futures::TryStreamExt as _;
    /// # async fn run() -> tangled::Result<()> {
    /// let tangled = tangled::instance();
    /// let core = tangled.resolve_repo("tangled.org", "core").await?;
    /// let page = tangled.repo(core).pulls().list().send().await?;
    /// let mut pulls = std::pin::pin!(page.into_stream(&tangled));
    /// while let Some(pull) = pulls.try_next().await? {
    ///     println!("{}", pull.title());
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn into_stream(self, client: &Tangled) -> impl futures::Stream<Item = Result<T>> + '_
    where
        T: 'static,
    {
        futures::stream::try_unfold(
            (self.items.into_iter(), self.next, self.cursor),
            move |(mut items, next, cursor)| async move {
                if let Some(item) = items.next() {
                    return Ok(Some((item, (items, next, cursor))));
                }
                let (Some(fetch), Some(cursor)) = (next, cursor) else {
                    return Ok(None);
                };
                let page = fetch(client, cursor).await?;
                let mut items = page.items.into_iter();
                Ok(items
                    .next()
                    .map(|item| (item, (items, page.next, page.cursor))))
            },
        )
    }
}

fn fetcher<T, F>(fetch: F) -> Arc<Fetch<T>>
where
    F: for<'c> Fn(&'c Tangled, String) -> futures::future::BoxFuture<'c, Result<Page<T>>>
        + Send
        + Sync
        + 'static,
{
    Arc::new(fetch)
}

impl<T> IntoIterator for Page<T> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;

    fn into_iter(self) -> Self::IntoIter {
        self.items.into_iter()
    }
}

impl<'a, T> IntoIterator for &'a Page<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.items.iter()
    }
}
