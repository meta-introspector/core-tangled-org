<script lang="ts">
	import { resolve } from "$app/paths";
	import Button from "$lib/components/ui/Button.svelte";
	import Link from "$lib/components/ui/Link.svelte";

	interface Props {
		message?: string;
	}

	let { message = "to add to the discussion." }: Props = $props();
</script>

<div
	class="flex flex-wrap items-center gap-xs rounded-sm border border-background-info-subtle-hover bg-background-info-subtle p-md"
>
	<Button variant="primary" insetShadow={true} href={resolve("/signup")}>Sign up</Button>
	<span>
		or
		<Link href={resolve("/login")} class="underline">Login</Link>
		{message}
	</span>
</div>
