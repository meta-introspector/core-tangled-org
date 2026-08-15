<script module lang="ts">
	export interface WelcomeKey {
		rkey: string;
		name: string;
		fingerprint?: string;
		createdAt: string;
	}
</script>

<script lang="ts">
	import Plus from "$icon/plus";
	import Button from "$lib/components/ui/Button.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import Field from "$lib/components/ui/Field.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import Textarea from "$lib/components/ui/Textarea.svelte";
	import KeyCard from "$lib/components/settings/KeyCard.svelte";
	import StepHeader from "./StepHeader.svelte";

	let {
		keys,
		onAdd,
		onDelete
	}: {
		keys: WelcomeKey[];
		onAdd: (name: string, key: string) => Promise<void>;
		onDelete: (rkey: string) => Promise<void>;
	} = $props();

	let name = $state("");
	let key = $state("");
	let adding = $state(false);
	let deleting = $state<string>();
	let error = $state<string>();

	const canAdd = $derived(name.trim() !== "" && key.trim() !== "");

	const add = async (event: SubmitEvent) => {
		event.preventDefault();
		if (!canAdd || adding) return;
		adding = true;
		error = undefined;
		try {
			await onAdd(name.trim(), key.trim());
			name = "";
			key = "";
		} catch (cause) {
			error = cause instanceof Error ? cause.message : "Could not add key. Try again.";
		} finally {
			adding = false;
		}
	};

	const remove = async (pubkey: WelcomeKey) => {
		if (deleting || !confirm(`Are you sure you want to delete the key ${pubkey.name}?`)) return;
		deleting = pubkey.rkey;
		error = undefined;
		try {
			await onDelete(pubkey.rkey);
		} catch (cause) {
			error = cause instanceof Error ? cause.message : "Could not delete key. Try again.";
		} finally {
			deleting = undefined;
		}
	};
</script>

<div class="flex flex-col gap-6">
	<StepHeader
		title="Add an SSH key"
		subtitle="Add a public SSH key to push to your repositories over SSH."
	/>

	<ErrorAlert label={error} />

	{#if keys.length > 0}
		<ul class="flex flex-col gap-3">
			{#each keys as pubkey (pubkey.rkey)}
				<li>
					<KeyCard
						name={pubkey.name}
						fingerprint={pubkey.fingerprint}
						createdAt={pubkey.createdAt}
						deleting={deleting === pubkey.rkey}
						onDelete={() => void remove(pubkey)}
					/>
				</li>
			{/each}
		</ul>
	{/if}

	<form class="flex flex-col gap-4" onsubmit={add}>
		<Field label="Key name" labelCase="normal">
			{#snippet children({ id })}
				<Input {id} placeholder="my-laptop" required bind:value={name} />
			{/snippet}
		</Field>

		<Field label="Public key" labelCase="normal">
			{#snippet children({ id })}
				<Textarea
					{id}
					size="small"
					rows={3}
					required
					placeholder="ssh-ed25519 AAAA..."
					bind:value={key}
				/>
			{/snippet}
		</Field>

		<Button type="submit" icon={Plus} disabled={!canAdd} loading={adding} class="ml-auto">
			Add key
		</Button>
	</form>
</div>
