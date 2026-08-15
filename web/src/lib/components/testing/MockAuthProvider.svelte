<script lang="ts">
	// story-only helper: injects a fake auth context so form stories can exercise
	// a real (failing) submission without a live session. the fake agent's fetch
	// handler always rejects, so putIssue/putComment land in the form's catch block.
	import { setContext, type Snippet } from "svelte";
	import { AUTH_KEY, type Auth } from "$lib/auth.svelte";

	interface Props {
		// message the fake agent rejects submissions with
		failWith?: string;
		// when false, injects a signed-out context (no agent / null did) so stories
		// can exercise the logged-out affordance
		signedIn?: boolean;
		children: Snippet;
	}

	let {
		failWith = "MockAuthProvider: network request failed, this error is intentional.",
		signedIn = true,
		children
	}: Props = $props();

	// props are fixed for this provider's lifetime, so a one-time snapshot is intended
	// svelte-ignore state_referenced_locally
	const agent = signedIn
		? {
				sub: "did:plc:alice",
				handle: () => Promise.reject(new Error(failWith))
			}
		: null;

	// svelte-ignore state_referenced_locally
	// SAFETY: a story stub. it carries only the members the components under test read,
	// and its agent stands in for an OAuthUserAgent without being one.
	const stub: unknown = signedIn
		? {
				agent,
				currentDid: "did:plc:alice",
				currentUser: { did: "did:plc:alice", handle: "alice.pds.tngl.boltless.dev" },
				bobbinUrl: "https://bobbin.story"
			}
		: { agent: null, currentDid: null, currentUser: null };
	// SAFETY: see the stub above.
	const auth = stub as Auth;

	setContext(AUTH_KEY, auth);
</script>

{@render children()}
