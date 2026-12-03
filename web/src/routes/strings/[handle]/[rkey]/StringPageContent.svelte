<script lang="ts">
	import { PDS } from "#lib/api/cob.ts";
	import { untrack } from "svelte";
	import { goto, refreshAll } from "$app/navigation";
	import { page } from "$app/state";
	import { resolve } from "$app/paths";
	import LineSquiggle from "$icon/line-squiggle";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { deleteString } from "#lib/api/strings.ts";
	import { createAction } from "#lib/action.svelte.ts";
	import Meta from "#lib/components/seo/Meta.svelte";
	import { stringCard } from "#lib/seo/og.ts";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import StringView from "#lib/components/strings/StringView.svelte";
	import StringForm from "#lib/components/strings/StringForm.svelte";
	import CommentSection from "#lib/components/comment/CommentSection.svelte";
	import { stringRawHref } from "#lib/components/strings/urls.ts";
	import type { CommentPage } from "#lib/components/comment/comments.ts";
	import type { MarkupContext } from "#lib/markup/paths.ts";
	import type { StringPage } from "./+page.server";

	interface Props {
		loaded: StringPage;
		markup: MarkupContext;
		bobbinUrl: string;
		initEdit: boolean;
		starCount: number | Promise<number>;
		viewerStarRkey: string | null | Promise<string | null>;
	}

	let { loaded, markup, bobbinUrl, initEdit, starCount, viewerStarRkey }: Props = $props();

	const auth = getAuth();

	let editingOverride = $state<boolean | undefined>(undefined);
	const isEditing = $derived(editingOverride ?? Boolean(initEdit && loaded.isOwner));

	let comments = $state<CommentPage>(untrack(() => loaded.comments));

	let editText = $state<string | null>(untrack(() => loaded.editContents));
	const startEdit = createAction(async () => {
		if (editText === null) {
			const response = await fetch(stringRawHref(loaded.ownerHandle, loaded.rkey));
			if (!response.ok) throw new Error("Could not load the string to edit");
			editText = await response.text();
		}
		editingOverride = true;
	});

	const removeAction = createAction(async () => {
		if (!confirm(`Are you sure you want to delete the string '${loaded.string.snippet.name}'?`))
			return;
		const agent = auth.agent;
		if (!agent) return;
		await deleteString(
			agent,
			createBobbinClient({ serviceUrl: bobbinUrl }),
			loaded.uri,
			loaded.cid
		);
		await goto(resolve(`/${loaded.ownerHandle}?tab=strings` as "/"));
	});

	const dropInitEdit = () => {
		if (!page.url.searchParams.has("edit")) return;
		const url = new URL(page.url.href);
		url.searchParams.delete("edit");
		goto(resolve(`${url.pathname}${url.search}` as "/"), { shallow: true, replace: true });
	};

	const handleSaved = async () => {
		editingOverride = false;
		editText = null;
		dropInitEdit();
		await refreshAll();
	};

	const handleCancelled = () => {
		editingOverride = false;
		dropInitEdit();
	};
</script>

<Meta
	title="{loaded.string.snippet.name} by {loaded.ownerHandle}"
	description={loaded.string.description || undefined}
	image={stringCard({
		ownerHandle: loaded.ownerHandle,
		ownerDid: loaded.ownerDid,
		filename: loaded.string.snippet.name,
		description: loaded.string.description,
		contents: loaded.preview,
		lineCount: loaded.blob.lines,
		createdAt: loaded.string.createdAt
	})}
/>

{#if isEditing && editText !== null}
	<div class="mx-auto w-full max-w-page py-xl">
		<div class="mb-md flex flex-col gap-xs px-md">
			<h1
				class="inline-flex items-center gap-xs typography-heading-4 text-foreground-default"
			>
				<LineSquiggle />
				Edit string
			</h1>
			<p class="text-foreground-muted">Editing {loaded.string.snippet.name}</p>
		</div>
		<StringForm
			mode="edit"
			rkey={loaded.rkey}
			swapRecord={loaded.cid}
			createdAt={loaded.string.createdAt}
			filename={loaded.string.snippet.name}
			description={loaded.string.description}
			content={editText}
			{bobbinUrl}
			onsaved={handleSaved}
			oncancel={handleCancelled}
		/>
	</div>
{:else}
	<div class="mx-auto flex w-full max-w-page flex-col gap-xl pt-sm pb-xl sm:pt-xl">
		{#if removeAction.error ?? startEdit.error}
			<ErrorAlert label={removeAction.error ?? startEdit.error} />
		{/if}

		<StringView
			ownerHandle={loaded.ownerHandle}
			ownerDid={loaded.ownerDid}
			rkey={loaded.rkey}
			string={loaded.string}
			blob={loaded.blob}
			{markup}
			isOwner={loaded.isOwner}
			uri={loaded.uri}
			cid={loaded.cid}
			{starCount}
			{viewerStarRkey}
			onedit={startEdit.run}
			ondelete={removeAction.run}
			deleting={removeAction.loading}
		/>

		<CommentSection
			bind:comments
			target={PDS}
			privateRepo={false}
			subjectUri={loaded.uri}
			subjectCid={loaded.cid}
			{bobbinUrl}
			{markup}
			class="mt-xs"
		/>
	</div>
{/if}
