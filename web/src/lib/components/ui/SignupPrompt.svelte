<script lang="ts">
	import { resolve } from "$app/paths";
	import Button from "#lib/components/ui/Button.svelte";
	import Link from "#lib/components/ui/Link.svelte";

	interface Props {
		message?: string;
	}

	let { message = "to add to the discussion." }: Props = $props();
</script>

<div
	class="@container flex flex-wrap items-center gap-xs rounded-md bg-background-info-subtle p-md edge-ring ring-background-info-subtle-hover"
>
	<Button
		variant="primary"
		href={resolve("/signup")}
		class="@max-[19rem]:min-h-7 @max-[19rem]:px-2 @max-[19rem]:typography-paragraph-small @max-[19rem]:[--btn-radius:var(--radius-sm)]"
	>
		Sign up
	</Button>
	<span class="typography-paragraph-regular @max-[19rem]:typography-paragraph-small">
		or
		<Link href={resolve("/login")} class="underline">Sign in</Link>
		{message}
	</span>
</div>
