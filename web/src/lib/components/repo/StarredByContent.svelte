<script lang="ts">
	import { isHandle, type ActorIdentifier, type Did } from "@atcute/lexicons/syntax";
	import { resolve } from "$app/paths";
	import Avatar from "#lib/components/ui/Avatar.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";

	interface Props {
		did: Did;
		handle: ActorIdentifier;
		createdAt: string;
	}

	let { did, handle, createdAt }: Props = $props();
</script>

<div class="flex items-center gap-sm">
	<div class="flex size-10 shrink-0 items-center justify-center">
		<Avatar {did} {handle} size="full" pixels={40} />
	</div>
	<div class="min-w-0 flex-1">
		<a
			href={resolve(`/${isHandle(handle) ? handle : did}` as "/")}
			class="block truncate text-foreground-default no-underline hover:underline"
		>
			{handle}
		</a>
		<p class="typography-paragraph-regular text-foreground-muted">
			Starred <TimeAgo value={createdAt} variant="full" />
		</p>
	</div>
</div>
