<script module lang="ts">
	import type { NotificationsPreview } from "#lib/notifications.svelte.ts";

	export interface MockNotificationsConfig {
		// what `preview()` answers; null is a signed-out or unconfigured deliberi
		preview?: NotificationsPreview | null;
	}

	// absent: no context at all, like a component rendered outside the root layout.
	// true or a config object: a stub context.
	export type MockNotificationsParam = boolean | MockNotificationsConfig | null;
</script>

<script lang="ts">
	// story-only decorator. the notifications store is set up by the root layout,
	// which a page story never renders, so a page reading it out of context would
	// throw on every visit. opt in with `parameters.notifications`.
	import { setContext, type Snippet } from "svelte";
	import { NOTIFICATIONS_KEY, type Notifications } from "#lib/notifications.svelte.ts";

	interface Props {
		notifications?: MockNotificationsParam;
		children: Snippet;
	}

	let { notifications: param, children }: Props = $props();

	// the parameter is fixed for this story's lifetime, so a one-time snapshot is intended
	// svelte-ignore state_referenced_locally
	const config: MockNotificationsConfig =
		typeof param === "object" && param !== null ? param : {};

	// svelte-ignore state_referenced_locally
	if (param != null && param !== false) {
		setContext(NOTIFICATIONS_KEY, {
			markEntityVisited: () => Promise.resolve(),
			preview: () => Promise.resolve(config.preview ?? null)
		} satisfies Notifications);
	}
</script>

{@render children()}
