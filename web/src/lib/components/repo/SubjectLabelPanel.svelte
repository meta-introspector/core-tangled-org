<script lang="ts">
	import type { ResolvedPathname } from "$app/types";
	import {
		BASIC_LABEL_VALUE,
		createRepoLabel,
		type AppliedLabels,
		type LabelView,
		type SubjectLabels
	} from "$lib/api/labels";
	import { atUriOf, didOf, labelKeyOf, type KnotOrigin } from "$lib/api/syntax";
	import { setTicketLabels } from "$lib/api/ticket";
	import { didFromUri, rkeyFromUri } from "$lib/api/uri";
	import { getAuth } from "$lib/auth.svelte";
	import LabelPanel, { type Label } from "$lib/components/repo/LabelPanel.svelte";
	import { labelHref } from "$lib/ticketQuery";

	interface Props {
		subject: string;
		repoUri: string;
		knot?: KnotOrigin;
		labels: SubjectLabels;
		listHref: string;
		settingsHref: string;
		canEdit?: boolean;
		summarize?: boolean;
		onwritten?: (cid: string) => void;
	}

	let {
		subject,
		repoUri,
		knot,
		labels,
		listHref,
		settingsHref,
		canEdit = false,
		summarize = false,
		onwritten
	}: Props = $props();

	const auth = getAuth();

	let applied = $derived<AppliedLabels>(labels.applied);

	let created = $state<LabelView[]>([]);

	const isOwner = $derived(auth.currentDid === didFromUri(repoUri));

	const allLabels = $derived<Label[]>(
		[...labels.definitions, ...created].map((definition) => ({
			key: definition.uri,
			name: definition.value.name,
			color: definition.value.color ?? "",
			href: labelHref(listHref, definition.value.name) as ResolvedPathname
		}))
	);

	const picked = $derived(allLabels.filter((label) => applied[label.key]?.length));

	const change = async (keys: string[]) => {
		const agent = auth.agent;
		if (!agent || !knot) return;
		const before = applied;
		const current = picked.map((label) => label.key);
		const add = keys.filter((key) => !current.includes(key));
		const remove = current.filter((key) => !keys.includes(key));
		if (add.length === 0 && remove.length === 0) return;
		const next = { ...before };
		for (const key of add) next[key] = [BASIC_LABEL_VALUE];
		for (const key of remove) delete next[key];
		applied = next;
		try {
			const written = await setTicketLabels(
				agent,
				knot,
				atUriOf(subject),
				keys.map((key) => labelKeyOf(rkeyFromUri(key)))
			);
			onwritten?.(written.cid);
		} catch {
			applied = before;
		}
	};

	const createLabel = async (name: string, color: string) => {
		const agent = auth.agent;
		if (!agent || !knot) return;
		const repoDid = didOf(didFromUri(subject));
		const label = await createRepoLabel(agent, knot, repoDid, auth.bobbinUrl, {
			name,
			color
		}).catch(() => null);
		if (!label) return;
		created = [...created, label];
		await change([...picked.map((current) => current.key), label.uri]);
	};
</script>

<LabelPanel
	labels={picked}
	{allLabels}
	canEdit={canEdit && !!auth.agent}
	onLabelsChange={change}
	onCreateLabel={canEdit && isOwner ? createLabel : undefined}
	settingsHref={canEdit && isOwner ? settingsHref : undefined}
	{summarize}
/>
