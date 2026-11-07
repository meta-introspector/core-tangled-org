<script lang="ts">
	import { onDestroy } from "svelte";
	import ChevronsUpDown from "$icon/chevrons-up-down";
	import { page } from "$app/state";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { listCollaborators } from "#lib/api/collaborators.ts";
	import type { Person } from "#lib/components/repo/tickets/TicketInfoBar.svelte";
	import type { RepoInfo } from "#lib/components/repo/types.ts";
	import Avatar from "#lib/components/ui/Avatar.svelte";
	import Combobox, { combobox } from "#lib/components/ui/Combobox.svelte";
	import {
		recommendPeople,
		suggestUsers,
		type UserSuggestion
	} from "#lib/components/ui/markdownSuggestions.ts";
	import type { MentionPerson } from "#lib/components/ui/mentionPeople.ts";
	import { selectField } from "#lib/components/ui/selectField.ts";

	const SEARCH_DELAY = 150;

	interface Props {
		value?: Person;
		people?: Person[];
		disabled?: boolean;
		id?: string;
	}

	let { value = $bindable(), people = [], disabled = false, id }: Props = $props();

	const bobbinUrl = $derived(page.data.publicConfig?.bobbinUrl as string | undefined);
	const bobbin = $derived(bobbinUrl ? createBobbinClient({ serviceUrl: bobbinUrl }) : undefined);
	const repo = $derived(page.data.repo as Promise<RepoInfo> | RepoInfo | undefined);
	const classes = combobox();
	const field = $derived(selectField({ disabled }));

	let results = $state<UserSuggestion[]>([]);
	let loading = $state(false);
	let timer: ReturnType<typeof setTimeout> | undefined;
	let request: AbortController | undefined;
	let collaborators: Promise<MentionPerson[]> | undefined;

	const known = $derived(
		people.flatMap((person) => (person.did ? [{ did: person.did, handle: person.handle }] : []))
	);

	const options = $derived(results.map((user) => ({ value: user.did, label: user.handle })));

	const collaboratorList = () => {
		collaborators ??= Promise.resolve(repo).then((info) =>
			info && bobbin ? listCollaborators(bobbin, info) : []
		);
		collaborators.catch(() => {
			collaborators = undefined;
		});
		return collaborators;
	};

	const settle = async (controller: AbortController, pending: Promise<UserSuggestion[]>) => {
		try {
			const found = await pending;
			if (controller.signal.aborted) return;
			results = found;
		} catch {
			if (controller.signal.aborted) return;
			results = [];
		}
		loading = false;
	};

	const search = (query: string) => {
		if (timer !== undefined) clearTimeout(timer);
		request?.abort();
		const controller = new AbortController();
		request = controller;
		loading = true;
		if (query === "") {
			void settle(controller, recommendPeople(known, collaboratorList, undefined));
			return;
		}
		const ctx = bobbin;
		if (!ctx) {
			results = [];
			loading = false;
			return;
		}
		timer = setTimeout(
			() => void settle(controller, suggestUsers(ctx, query, controller.signal)),
			SEARCH_DELAY
		);
	};

	const select = (did: string) => {
		const user = results.find((result) => result.did === did);
		if (user) value = { did: user.did, handle: user.handle };
	};

	onDestroy(() => {
		if (timer !== undefined) clearTimeout(timer);
		request?.abort();
	});
</script>

<Combobox
	{id}
	{options}
	value={value?.did ?? ""}
	onSelect={select}
	onSearch={search}
	{loading}
	{disabled}
	label="Assignee"
	searchPlaceholder="Search people…"
	emptyLabel={loading ? "Searching…" : "No people found"}
>
	{#snippet trigger({ props })}
		<button
			type="button"
			class={field.box({ class: classes.trigger({ class: "select-none" }) })}
			aria-label="Assignee"
			{...props}
		>
			{#if value?.did}
				<Avatar did={value.did} handle={value.handle} size="small" />
				<span class={classes.value()}>{value.handle ?? value.did}</span>
			{:else}
				<span class={combobox({ placeholder: true }).value()}>Select an assignee</span>
			{/if}
			<ChevronsUpDown class={field.chevron({ class: "size-3.5" })} aria-hidden="true" />
		</button>
	{/snippet}
	{#snippet option(item)}
		<Avatar did={item.value} handle={item.label} size="small" />
		<span class={classes.optionLabel()}>{item.label}</span>
	{/snippet}
</Combobox>
