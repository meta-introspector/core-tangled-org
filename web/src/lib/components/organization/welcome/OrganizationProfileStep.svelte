<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const organizationAvatarPicker = tv({
		slots: {
			label: "flex size-40 cursor-pointer flex-col items-center justify-center gap-1 overflow-hidden rounded-full border border-border-default text-foreground-subtle transition-colors focus-within:outline-2 focus-within:outline-offset-2 focus-within:outline-border-focus hover:bg-background-subtle",
			image: "size-full rounded-full object-cover",
			placeholder: "flex flex-col items-center justify-center gap-1"
		}
	});

	export type OrganizationAvatarPickerVariants = VariantProps<typeof organizationAvatarPicker>;

	export interface OrganizationProfileDraft {
		description: string;
		website: string;
		bluesky: string;
		avatarFile: File | null;
		avatarPreview?: string;
	}
</script>

<script lang="ts">
	import { prefersReducedMotion } from "svelte/motion";
	import Camera from "$icon/camera";
	import Field from "$lib/components/ui/Field.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import StepHeader from "$lib/components/welcome/StepHeader.svelte";

	let { draft, handle }: { draft: OrganizationProfileDraft; handle: string } = $props();

	const slot = organizationAvatarPicker();
	const acceptedTypes: Record<string, true> = { "image/png": true, "image/jpeg": true };
	const uid = $props.id();
	const pictureErrorId = `${uid}-picture-error`;
	let pictureError = $state<string>();

	const pick = (event: Event) => {
		const file = (event.currentTarget as HTMLInputElement).files?.[0];
		if (!file) return;
		if (!acceptedTypes[file.type]) {
			pictureError = "Choose a PNG or JPEG image.";
			return;
		}
		if (file.size > 1_000_000) {
			pictureError = "Profile pictures must be 1 MB or smaller.";
			return;
		}
		if (draft.avatarPreview) URL.revokeObjectURL(draft.avatarPreview);
		draft.avatarFile = file;
		draft.avatarPreview = URL.createObjectURL(file);
		pictureError = undefined;
	};
</script>

<div class="flex flex-col gap-6">
	<StepHeader
		title="Set up @{handle}"
		subtitle="Tell people what this organization works on. All fields are optional."
	/>

	<div class="flex flex-col gap-6 md:flex-row">
		<div class="flex shrink-0 justify-center md:block">
			<label class={slot.label()}>
				{#if draft.avatarPreview}
					<img
						src={draft.avatarPreview}
						alt="The organization's new avatar"
						class={slot.image()}
						class:avatar-preview-enter={!prefersReducedMotion.current}
					/>
				{:else}
					<span class={slot.placeholder()}>
						<Camera class="size-6" aria-hidden="true" />
						<span class="typography-paragraph-small">Upload picture</span>
					</span>
				{/if}
				<input
					type="file"
					accept="image/png,image/jpeg"
					class="sr-only"
					aria-describedby={pictureErrorId}
					aria-invalid={pictureError ? "true" : undefined}
					onchange={pick}
				/>
			</label>
			<p
				id={pictureErrorId}
				role="status"
				class="mt-2 typography-paragraph-small text-foreground-danger"
			>
				{pictureError ?? ""}
			</p>
		</div>

		<div class="flex min-w-0 flex-1 flex-col gap-4">
			<Field label="Description" labelCase="normal">
				{#snippet children({ id })}
					<Input
						{id}
						placeholder="What this organization works on"
						bind:value={draft.description}
					/>
				{/snippet}
			</Field>

			<Field label="Website" labelCase="normal">
				{#snippet children({ id })}
					<Input {id} placeholder="example.com" bind:value={draft.website} />
				{/snippet}
			</Field>

			<Field label="Bluesky" labelCase="normal">
				{#snippet children({ id })}
					<Input {id} placeholder="organization.bsky.social" bind:value={draft.bluesky} />
				{/snippet}
			</Field>
		</div>
	</div>
</div>

<style>
	.avatar-preview-enter {
		transition:
			opacity 220ms cubic-bezier(0.23, 1, 0.32, 1),
			scale 220ms cubic-bezier(0.23, 1, 0.32, 1);

		@starting-style {
			opacity: 0;
			scale: 0.94;
		}
	}
</style>
