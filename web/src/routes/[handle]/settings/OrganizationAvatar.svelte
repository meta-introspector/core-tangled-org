<script lang="ts">
	import AvatarForm from "$lib/components/settings/AvatarForm.svelte";

	interface Props {
		identity: { handle: string };
	}

	let { identity }: Props = $props();
</script>

<AvatarForm
	backHref={`/${identity.handle}?tab=settings`}
	description="Upload a new image (PNG or JPEG, max 5MB) or remove the current avatar."
/>
