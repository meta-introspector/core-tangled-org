<script module lang="ts">
	// fixture accounts, in the order `accounts: <count>` hands them out
	export const mockAccounts = [
		{ did: "did:plc:alice", handle: "alice.tngl.sh" },
		{ did: "did:plc:bob", handle: "bob.tngl.sh" },
		{ did: "did:plc:charlie", handle: "charlie.tngl.sh" }
	];

	export interface MockAuthConfig {
		// how many fixture accounts to sign in, or the exact accounts to use
		accounts?: number | { did: string; handle: string }[];
		// dids whose session is expired: agentFor rejects and drops the account
		expired?: string[];
		// answer xrpc calls instead of failing them, so a story can reach a success state
		respond?: (pathname: string, init: RequestInit) => Response | Promise<Response>;
		scope?: string;
	}

	// absent: no auth context at all, like a story with no provider.
	// false: a signed-out context. true or a config object: signed in.
	export type MockAuthParam = boolean | MockAuthConfig | null;
</script>

<script lang="ts">
	// story-only decorator, applied to every story from .storybook/preview.ts. it injects a fake
	// auth context so form stories can exercise a real submission without a live session. the
	// fake agent's fetch handler rejects unless the story passes `respond`, so putComment lands
	// in the form's catch block by default.
	import { setContext, type Snippet } from "svelte";
	import { AUTH_KEY, type Auth } from "#lib/auth.svelte.ts";
	import oauthMetadata from "#lib/oauth-client-metadata.ts";
	import { STORYBOOK_BOBBIN_URL } from "./publicConfig.ts";

	interface Props {
		auth?: MockAuthParam;
		children: Snippet;
	}

	let { auth: param, children }: Props = $props();

	const failWith = "MockAuth: network request failed, this error is intentional.";
	const bobbinUrl = STORYBOOK_BOBBIN_URL;

	// the parameter is fixed for this story's lifetime, so a one-time snapshot is intended
	// svelte-ignore state_referenced_locally
	const config: MockAuthConfig = typeof param === "object" && param !== null ? param : {};
	// svelte-ignore state_referenced_locally
	const mode = param == null ? "absent" : param === false ? "signed-out" : "signed-in";

	const requested = config.accounts ?? 1;
	const seed = typeof requested === "number" ? mockAccounts.slice(0, requested) : requested;
	const expired = config.expired ?? [];

	let knownAccounts = $state(seed.map((account, index) => ({ ...account, addedAt: index })));

	const agent = {
		get sub() {
			return knownAccounts[0]?.did;
		},
		session: {
			info: { aud: "https://pds.example.test" },
			token: { scope: config.scope ?? oauthMetadata.scope }
		},
		handle: (pathname: string, init: RequestInit) =>
			config.respond
				? Promise.resolve(config.respond(pathname, init))
				: Promise.reject(new Error(failWith))
	};

	const signedIn = {
		agent,
		get currentDid() {
			return knownAccounts[0]?.did ?? null;
		},
		get currentUser() {
			return knownAccounts[0] ?? null;
		},
		get accounts() {
			return knownAccounts;
		},
		hasAccount: (did: string) => knownAccounts.some((account) => account.did === did),
		adoptHandle: (handle: string) => {
			knownAccounts = knownAccounts.map((account, index) =>
				index === 0 ? { ...account, handle } : account
			);
		},
		agentFor: (did: string) => {
			if (!expired.includes(did)) return Promise.resolve(agent);
			const handle = knownAccounts.find((account) => account.did === did)?.handle ?? did;
			knownAccounts = knownAccounts.filter((account) => account.did !== did);
			return Promise.reject(
				new Error(`${handle}'s session expired. Sign in again to act as them.`)
			);
		},
		bobbinUrl
	};

	const signedOut = {
		agent: null,
		currentDid: null,
		currentUser: null,
		accounts: [],
		hasAccount: () => false,
		bobbinUrl
	};

	if (mode !== "absent") {
		setContext(AUTH_KEY, (mode === "signed-in" ? signedIn : signedOut) as unknown as Auth);
	}
</script>

{@render children()}
