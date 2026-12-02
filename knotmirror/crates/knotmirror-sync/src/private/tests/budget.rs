use super::recovery::TestClock;
use super::*;

#[tokio::test]
async fn a_spaces_page_holding_more_than_it_was_asked_for_is_refused() {
    let Some(world) = world().await else {
        return;
    };
    world.knot.state.extra_spaces.store(1_000, Ordering::SeqCst);

    let host = KnotHost::parse(&world.knot.url).unwrap();

    let listing = world.worker.shared.list_at(&host).await;

    assert!(
        listing.is_err(),
        "a page of 1000 spaces for a limit of 100 was taken: {} spaces",
        listing.map_or(0, |listing| listing.spaces.len()),
    );
}

#[tokio::test]
async fn a_spaces_listing_stops_reading_at_its_byte_budget() {
    let Some(world) = world().await else {
        return;
    };
    world.knot.state.endless.store(true, Ordering::SeqCst);
    world.knot.state.padding.store(4 << 20, Ordering::SeqCst);

    let host = KnotHost::parse(&world.knot.url).unwrap();

    let listing = world.worker.shared.list_at(&host).await;

    assert!(
        listing.is_err() && world.knot.listings() < PAGE_LIMIT,
        "a knot padding every page with 4 MiB was read for {} pages",
        world.knot.listings(),
    );
}

#[tokio::test]
async fn a_spaces_listing_past_its_deadline_stops_paging() {
    for (wall_only, pages) in [(true, PAGE_LIMIT), (false, 1)] {
        let clock = Arc::new(TestClock::default());
        let Some(world) = world_at(clock.clone()).await else {
            return;
        };
        world.knot.state.endless.store(true, Ordering::SeqCst);
        world.knot.hold_listings();
        let host = KnotHost::parse(&world.knot.url).unwrap();

        let (listing, ()) = tokio::join!(world.worker.shared.list_at(&host), async {
            world.knot.listing_after(0).await;
            if wall_only {
                clock.set(86_400);
            } else {
                clock.advance_monotonic(86_400);
            }
            world.knot.release_listings();
        });

        assert!(!listing.unwrap().complete);
        assert_eq!(world.knot.listings(), pages);
    }
}
