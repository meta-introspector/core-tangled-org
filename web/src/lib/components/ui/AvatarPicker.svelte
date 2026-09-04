<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const avatarPicker = tv({
		slots: {
			label: "flex aspect-square w-full cursor-pointer flex-col items-center justify-center gap-1 overflow-hidden rounded-full border border-border-default text-foreground-subtle transition-colors focus-within:outline-2 focus-within:outline-offset-2 focus-within:outline-border-focus hover:bg-background-subtle",
			image: "size-full rounded-full object-cover",
			placeholder: "flex flex-col items-center justify-center gap-1"
		}
	});
	export type AvatarPickerVariants = VariantProps<typeof avatarPicker>;
</script>

<script lang="ts">
	import Camera from "$icon/camera";

	interface Props {
		file?: File;
		class?: string;
	}

	let { file = $bindable(), class: className }: Props = $props();

	const ACCEPTED_TYPES: Record<string, true> = { "image/png": true, "image/jpeg": true };
	const MAX_BYTES = 1_000_000;

	const slot = avatarPicker();
	let error = $state<string>();
	let preview = $state<string>();

	// tracks `file` (not just set directly by pick()) so a preview also
	// appears when `file` is seeded from outside the component. the cleanup
	// revokes each url exactly once — the previous one when `file` changes
	// again, or the last one on destroy — rather than leaking every
	// intermediate blob url a $derived recompute would produce.
	$effect(() => {
		if (!file) {
			preview = undefined;
			return;
		}
		const url = URL.createObjectURL(file);
		preview = url;
		return () => URL.revokeObjectURL(url);
	});

	const pick = (event: Event) => {
		const picked = (event.currentTarget as HTMLInputElement).files?.[0];
		if (!picked) return;
		if (!ACCEPTED_TYPES[picked.type]) {
			error = "Choose a PNG or JPEG image.";
			return;
		}
		if (picked.size > MAX_BYTES) {
			error = "Profile pictures must be 1 MB or smaller.";
			return;
		}
		file = picked;
		error = undefined;
	};
</script>

<div class={["w-full", className]}>
	<label class={slot.label()}>
		{#if preview}
			<img src={preview} alt="Avatar" class={slot.image()} />
		{:else}
			<span class={slot.placeholder()}>
				<Camera class="size-8" aria-hidden="true" />
			</span>
		{/if}
		<input
			type="file"
			accept="image/png,image/jpeg"
			class="sr-only"
			aria-invalid={error ? "true" : undefined}
			onchange={pick}
		/>
	</label>
</div>
{#if error}
	<p class="typography-paragraph-small text-foreground-danger">{error}</p>
{/if}
