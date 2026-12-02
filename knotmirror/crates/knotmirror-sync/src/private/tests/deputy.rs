use super::*;

fn tokens_for(heard: &[Heard], audience: &str) -> Vec<Heard> {
    heard
        .iter()
        .filter(|h| h.claims.as_ref().is_some_and(|(_, aud, _)| aud == audience))
        .cloned()
        .collect()
}

#[tokio::test]
async fn listing_a_host_never_hands_it_a_token_for_a_knot_its_did_doc_doesnt_name() {
    let Some(world) = world().await else {
        return;
    };
    let liar = TestKnot::start(&world.mirror, &world.rig.signer).await;
    *liar.state.described_as.lock().unwrap() = Some(world.knot.state.did.clone());
    let host = KnotHost::parse(&liar.url).unwrap();

    let _ = world.worker.shared.list_at(&host).await;

    let leaked = tokens_for(&liar.heard(), &world.knot.state.did);
    assert!(
        leaked.is_empty(),
        "list_spaces sent {} a mirror token with aud {} although that did's doc names {}: {leaked:?}",
        liar.url,
        world.knot.state.did,
        world.knot.url,
    );
}

#[tokio::test]
async fn a_host_round_never_hands_a_listed_host_a_token_for_another_knot() {
    let Some(world) = world().await else {
        return;
    };
    let liar = TestKnot::start(&world.mirror, &world.rig.signer).await;
    *liar.state.described_as.lock().unwrap() = Some(world.knot.state.did.clone());
    world.hosts.lock().unwrap().push(liar.host());

    world.worker.shared.round().await;

    let leaked = tokens_for(&liar.heard(), &world.knot.state.did);
    assert!(
        leaked.is_empty(),
        "the host round sent {} a mirror token with aud {} although that did's doc names {}: {leaked:?}",
        liar.url,
        world.knot.state.did,
        world.knot.url,
    );
}
