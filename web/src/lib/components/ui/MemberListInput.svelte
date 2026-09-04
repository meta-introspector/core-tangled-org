<script lang="ts">
	import { onDestroy } from "svelte";
	import { createBobbinClient } from "$lib/api/client";
	import { searchActorsTypeahead, type ActorSuggestion } from "$lib/api/search";
	import Input from "$lib/components/ui/Input.svelte";
	import type { InputTag } from "$lib/components/ui/inputField";
	import User from "$lib/components/ui/User.svelte";

	interface Props {
		bobbinUrl: string;
		tags: InputTag[];
		label?: string;
		placeholder?: string;
		hint?: string;
		class?: string;
	}

	let {
		bobbinUrl,
		tags = $bindable([]),
		label = "Members",
		placeholder = "Add a member",
		hint = "Pick from the list, or type a handle",
		class: className
	}: Props = $props();

	const bobbin = $derived(createBobbinClient({ serviceUrl: bobbinUrl }));

	let suggestions = $state<InputTag[]>([]);
	let timer: ReturnType<typeof setTimeout> | undefined;
	let request: AbortController | undefined;

	const loadActors = async (query: string) => {
		const controller = new AbortController();
		request = controller;
		try {
			const result = await searchActorsTypeahead(
				bobbin,
				{ q: query, limit: 8 },
				{ signal: controller.signal }
			);
			if (controller.signal.aborted) return;
			suggestions = result.actors.map(
				(actor: ActorSuggestion): InputTag => ({ value: actor.handle, field: actor.did })
			);
		} catch {
			if (!controller.signal.aborted) suggestions = [];
		}
	};

	const onSearch = (query: string) => {
		if (timer !== undefined) clearTimeout(timer);
		request?.abort();
		if (query === "") {
			suggestions = [];
			return;
		}
		timer = setTimeout(() => void loadActors(query), 150);
	};

	onDestroy(() => {
		if (timer !== undefined) clearTimeout(timer);
		request?.abort();
	});
</script>

<Input
	rich
	bind:tags
	{suggestions}
	{onSearch}
	{label}
	{placeholder}
	{hint}
	emptyLabel="No matches"
	class={className}
>
	{#snippet tag(t)}
		<User handle={t.value} size="regular" link={false} />
	{/snippet}
	{#snippet suggestion(t)}
		<User handle={t.value} size="regular" link={false} />
	{/snippet}
</Input>
