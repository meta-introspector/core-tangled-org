<script lang="ts">
	import { getAuth } from "#lib/auth.svelte.ts";
	import type { KnotOrigin } from "#lib/api/syntax.ts";
	import CommentBox from "#lib/components/comment/CommentBox.svelte";
	import CommentList from "#lib/components/comment/CommentList.svelte";
	import OlderComments from "#lib/components/comment/OlderComments.svelte";
	import SignupPrompt from "#lib/components/ui/SignupPrompt.svelte";
	import {
		threadsOf,
		withComment,
		withEdited,
		withOlderPage,
		withRemoved,
		type CommentPage,
		type ThreadInput
	} from "#lib/components/comment/comments.ts";
	import type { MarkupContext } from "#lib/markup/paths.ts";
	import { LiveComments } from "#lib/live/comments.svelte.ts";

	interface Props {
		comments: CommentPage;
		subjectUri: string;
		subjectCid?: string;
		markup: MarkupContext;
		knot?: KnotOrigin;
		bobbinUrl?: string;
		class?: string;
	}

	let {
		comments = $bindable(),
		subjectUri,
		subjectCid,
		markup,
		knot,
		bobbinUrl,
		class: className = ""
	}: Props = $props();

	const auth = getAuth();

	const threads = $derived(threadsOf(comments));
	// a live comment can land before the write that made it returns
	const shown = (uri: string) => comments.inputs.find(({ comment }) => comment.uri === uri);
	const onsubmitted = (submitted: ThreadInput) => {
		comments = shown(submitted.comment.uri)
			? withEdited(comments, submitted)
			: withComment(comments, submitted);
	};
	const onedited = (edited: ThreadInput) => {
		comments = withEdited(comments, edited);
	};
	const ondeleted = (uri: string) => {
		const input = shown(uri);
		if (input && !input.comment.deleted) comments = withRemoved(comments, uri);
	};

	LiveComments.follow({
		get subjectUri() {
			return subjectUri;
		},
		get bobbinUrl() {
			return bobbinUrl;
		},
		get viewerDid() {
			return auth.currentDid ?? undefined;
		},
		cidOf: (uri) => {
			const input = shown(uri);
			return input && !input.comment.deleted ? input.comment.cid : null;
		},
		upsert: onsubmitted,
		remove: ondeleted
	});
</script>

<div class={["flex flex-col gap-md", className]}>
	<OlderComments
		{subjectUri}
		cursor={comments.cursor}
		{bobbinUrl}
		onpage={(page) => (comments = withOlderPage(comments, page))}
	/>
	<CommentList
		{threads}
		{subjectUri}
		{subjectCid}
		{markup}
		{knot}
		{onsubmitted}
		{onedited}
		{ondeleted}
	/>

	{#if auth.currentDid}
		<CommentBox
			{subjectUri}
			{subjectCid}
			authorDid={auth.currentDid}
			authorHandle={auth.currentUser?.handle ?? ""}
			{markup}
			{knot}
			{onsubmitted}
		/>
	{:else}
		<SignupPrompt />
	{/if}
</div>
