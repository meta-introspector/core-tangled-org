<script lang="ts">
	import { page } from "$app/state";
	import AvatarForm from "$lib/components/settings/AvatarForm.svelte";

	const handle = $derived(decodeURIComponent(page.params.handle ?? ""));
</script>

<AvatarForm
	backHref={`/${handle}/settings`}
	description="Upload a new image (PNG or JPEG, max 5MB) or remove the current avatar."
/>
