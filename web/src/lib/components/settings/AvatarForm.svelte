<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { createAction } from "#lib/action.svelte.ts";
	import Avatar from "#lib/components/ui/Avatar.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import DrillDown from "#lib/components/settings/DrillDown.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import FormRow from "#lib/components/settings/FormRow.svelte";
	import FormActions from "#lib/components/settings/FormActions.svelte";
	import ImageIcon from "$icon/image";
	import Upload from "$icon/upload";
	import Trash from "$icon/trash";
	import Cross from "$icon/cross";

	interface Props {
		backHref: string;
		did?: string;
		handle?: string;
		hasAvatar?: boolean;
		error?: string;
		onsave: (image: File | null) => Promise<void>;
	}

	let { backHref, did, handle, hasAvatar = false, error, onsave }: Props = $props();

	let input = $state<HTMLInputElement>();
	let file = $state<File | null>(null);

	const preview = $derived(file ? URL.createObjectURL(file) : undefined);
	$effect(() => {
		const url = preview;
		return () => {
			if (url) URL.revokeObjectURL(url);
		};
	});

	const save = createAction(async (image: File | null) => {
		await onsave(image);
		await goto(resolve(backHref as "/"));
	});
	const removing = $derived(save.loading && save.args?.[0] === null);

	let confirmRemove = $state(false);
	const remove = async () => {
		await save.run(null);
		if (!save.error) confirmRemove = false;
	};
</script>

<DrillDown
	backLabel="Profile"
	{backHref}
	title="Upload or remove avatar"
	description="Upload a PNG or JPEG up to 1 MB, or remove the current avatar. Others may see your previous avatar for a while after you change it."
>
	<ErrorAlert label={error ?? save.error} />

	<SettingsList padding="small">
		<FormRow label="Avatar">
			<div class="flex items-center justify-end gap-md">
				<Avatar {did} {handle} src={preview} size="full" pixels={48} class="size-12" />
				<span class="typography-paragraph-regular text-foreground-muted">
					{file ? file.name : "No file selected."}
				</span>
				<input
					data-testid="avatarFileInput"
					bind:this={input}
					type="file"
					accept="image/png,image/jpeg"
					class="hidden"
					onchange={(e) => (file = e.currentTarget.files?.[0] ?? null)}
				/>
				<Button icon={ImageIcon} onclick={() => input?.click()}>Browse…</Button>
			</div>
		</FormRow>
	</SettingsList>

	<FormActions>
		{#snippet start()}
			<Button
				variant="danger"
				icon={Trash}
				disabled={!hasAvatar || save.loading}
				loading={removing}
				onclick={() => (confirmRemove = true)}
			>
				Remove avatar
			</Button>
		{/snippet}
		<Button href={resolve(backHref as "/")} icon={Cross}>Cancel</Button>
		<Button
			data-testid="uploadAvatar"
			variant="primary"
			icon={Upload}
			disabled={!file || save.loading}
			loading={save.loading && !removing}
			onclick={() => file && save.run(file)}
		>
			Upload
		</Button>
	</FormActions>
</DrillDown>

<ConfirmModal
	bind:open={confirmRemove}
	title="Remove avatar?"
	description="Your profile will show the default avatar."
	confirmLabel="Remove"
	loading={removing}
	onconfirm={remove}
/>
