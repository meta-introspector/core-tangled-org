<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import StringView from "#lib/components/strings/StringView.svelte";
	import {
		codeBlob,
		codeRecord,
		markdownBlob,
		markdownRecord
	} from "#lib/components/strings/StringView.samples.ts";
	import { sampleMarkup } from "#fixtures/comments.ts";

	const { Story } = defineMeta({
		title: "Strings/StringView",
		component: StringView,
		tags: ["autodocs"],
		parameters: { auth: true },
		args: {
			ownerHandle: "alice.tangled.org",
			ownerDid: "did:plc:alice",
			rkey: "3l7abc",
			string: codeRecord,
			blob: codeBlob,
			isOwner: true,
			uri: "at://did:plc:alice/org.tangled.snippet.string/3l7abc",
			starCount: 5,
			viewerStarRkey: null,
			markup: sampleMarkup
		}
	});
</script>

<Story name="CodeFile" parameters={{ layout: "fullscreen" }} />

<Story
	name="MarkdownSkeletonFixture"
	args={{
		rkey: "3l7xyz",
		string: markdownRecord,
		blob: markdownBlob,
		uri: "at://did:plc:alice/org.tangled.snippet.string/3l7xyz"
	}}
/>

<Story name="NonOwner" args={{ isOwner: false }} />
