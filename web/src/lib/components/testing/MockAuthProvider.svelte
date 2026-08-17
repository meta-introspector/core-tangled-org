<script module lang="ts">
	export const mockAccounts = [
		{ did: "did:plc:alice", handle: "alice.pds.tngl.boltless.dev" },
		{ did: "did:plc:bob", handle: "bob.pds.tngl.boltless.dev" },
		{ did: "did:plc:carol", handle: "carol.pds.tngl.boltless.dev" }
	];
</script>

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
		accounts?: { did: string; handle: string }[];
		// dids whose session is expired
		expired?: string[];
		children: Snippet;
	}

	let {
		failWith = "MockAuthProvider: network request failed, this error is intentional.",
		signedIn = true,
		accounts = [mockAccounts[0]],
		expired = [],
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
	let knownAccounts = $state(accounts.map((account, index) => ({ ...account, addedAt: index })));

	// svelte-ignore state_referenced_locally
	const auth = (signedIn
		? {
				agent,
				currentDid: knownAccounts[0]?.did ?? null,
				currentUser: knownAccounts[0] ?? null,
				get accounts() {
					return knownAccounts;
				},
				hasAccount: (did: string) => knownAccounts.some((account) => account.did === did),
				agentFor: (did: string) => {
					if (!expired.includes(did)) return Promise.resolve(agent);
					const handle =
						knownAccounts.find((account) => account.did === did)?.handle ?? did;
					knownAccounts = knownAccounts.filter((account) => account.did !== did);
					return Promise.reject(
						new Error(`${handle}'s session expired. Sign in again to act as them.`)
					);
				},
				bobbinUrl: "https://bobbin.story"
			}
		: {
				agent: null,
				currentDid: null,
				currentUser: null,
				accounts: [],
				hasAccount: () => false
			}) as unknown as Auth;

	setContext(AUTH_KEY, auth);
</script>

{@render children()}
