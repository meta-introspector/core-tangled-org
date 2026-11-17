<script module lang="ts">
	import type { Person } from "#lib/components/repo/tickets/TicketInfoBar.svelte";

	export const sameAssignees = (a: readonly Person[], b: readonly Person[]) =>
		a.length === b.length && a.every((person) => b.some((other) => other.did === person.did));
</script>

<script lang="ts">
	import { onDestroy } from "svelte";
	import ChevronsUpDown from "$icon/chevrons-up-down";
	import { page } from "$app/state";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { listCollaborators } from "#lib/api/collaborators.ts";
	import type { RepoInfo } from "#lib/components/repo/types.ts";
	import User from "#lib/components/ui/User.svelte";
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
		value?: Person[];
		people?: Person[];
		disabled?: boolean;
		id?: string;
		onclose?: () => void;
	}

	let { value = $bindable([]), people = [], disabled = false, id, onclose }: Props = $props();

	const bobbinUrl = $derived(page.data.publicConfig?.bobbinUrl as string | undefined);
	const bobbin = $derived(bobbinUrl ? createBobbinClient({ serviceUrl: bobbinUrl }) : undefined);
	const repo = $derived(page.data.repo as Promise<RepoInfo> | RepoInfo | undefined);
	const classes = combobox();
	const field = $derived(selectField({ disabled }));

	let results = $state<UserSuggestion[]>([]);
	let pinned = $state<Person[]>([]);
	let loading = $state(false);
	let timer: ReturnType<typeof setTimeout> | undefined;
	let request: AbortController | undefined;
	let collaborators: Promise<MentionPerson[]> | undefined;

	const known = $derived(
		people.flatMap((person) => (person.did ? [{ did: person.did, handle: person.handle }] : []))
	);

	const picked = $derived(value.flatMap((person) => (person.did ? [person.did] : [])));

	const options = $derived([
		...pinned.flatMap((person) =>
			person.did && !results.some((user) => user.did === person.did)
				? [{ value: person.did, label: person.handle ?? person.did }]
				: []
		),
		...results.map((user) => ({ value: user.did, label: user.handle }))
	]);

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
		pinned = query === "" ? value : [];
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

	const toggle = (did: string) => {
		if (value.some((person) => person.did === did)) {
			value = value.filter((person) => person.did !== did);
			return;
		}
		const option = options.find((item) => item.value === did);
		value = [...value, { did, handle: option?.label }];
	};

	onDestroy(() => {
		if (timer !== undefined) clearTimeout(timer);
		request?.abort();
	});
</script>

<Combobox
	{id}
	{options}
	multiple
	values={picked}
	onToggle={toggle}
	onSearch={search}
	onClose={onclose}
	{loading}
	{disabled}
	label="Assignees"
	searchPlaceholder="Search people…"
	emptyLabel={loading ? "Searching…" : "No people found"}
>
	{#snippet trigger({ props })}
		<button
			type="button"
			class={field.box({ class: classes.trigger() })}
			aria-label="Assignees"
			{...props}
		>
			{#if value.length > 0}
				<span class="flex min-w-0 flex-1 items-center gap-xs overflow-hidden">
					{#each value as person, index (person.did ?? person.handle)}
						<span class="flex min-w-0 items-center">
							<User
								did={person.did}
								handle={person.handle}
							/>{#if index < value.length - 1},{/if}
						</span>
					{/each}
				</span>
			{:else}
				<span class={combobox({ placeholder: true }).value()}>Select assignees</span>
			{/if}
			<ChevronsUpDown class={field.chevron({ class: "size-3.5" })} aria-hidden="true" />
		</button>
	{/snippet}
	{#snippet option(item)}
		<User did={item.value} handle={item.label} class="flex-1" />
	{/snippet}
</Combobox>
