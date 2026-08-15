<script lang="ts">
	// a helper for the stories only. it puts a fake auth context in place, so a form story
	// can run a real submission that fails, with no live session. the fetch handler of the
	// fake agent always rejects, so putIssue and putComment go to the form's catch block.
	import { setContext, type Snippet } from "svelte";
	import { AUTH_KEY, type Auth } from "$lib/auth.svelte";

	interface Props {
		// the message that the fake agent rejects a submission with
		failWith?: string;
		// when this is false, the context is a signed-out one, with no agent and a null
		// did, so a story can show the signed-out controls
		signedIn?: boolean;
		children: Snippet;
	}

	let {
		failWith = "MockAuthProvider: network request failed, this error is intentional.",
		signedIn = true,
		children
	}: Props = $props();

	// the props do not change while this provider exists, so one snapshot is correct here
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
