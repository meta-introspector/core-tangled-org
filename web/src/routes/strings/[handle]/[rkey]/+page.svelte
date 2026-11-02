<script lang="ts">
	import { page } from "$app/state";
	import { Skeleton } from "skullet/svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import StringView from "#lib/components/strings/StringView.svelte";
	import { codeBlob, codeRecord } from "#lib/components/strings/StringView.samples.ts";
	import StringPageContent from "#routes/strings/[handle]/[rkey]/StringPageContent.svelte";
	import { repoMarkupContext } from "#lib/markup/pageContext.ts";

	let { data } = $props();
</script>

{#key `${page.params.handle}/${page.params.rkey}`}
	<Pending>
		{#snippet skeleton()}
			<div class="mx-auto w-full max-w-page py-xl">
				<Skeleton loading>
					<StringView
						ownerHandle="alice.tangled.org"
						ownerDid="did:plc:alice"
						rkey="3l7abc"
						string={codeRecord}
						blob={codeBlob}
						isOwner
						uri="at://did:plc:alice/org.tangled.snippet.string/3l7abc"
						starCount={5}
						viewerStarRkey={null}
						markup={repoMarkupContext("strings/alice.tangled.org", "3l7abc")}
					/>
				</Skeleton>
			</div>
		{/snippet}
		<StringPageContent
			loaded={await data.page}
			// FIXME: relative links don't resolve. a string has no ref, rkey stands in for it
			markup={repoMarkupContext(`strings/${page.params.handle}`, page.params.rkey ?? "")}
			bobbinUrl={data.publicConfig.bobbinUrl}
			initEdit={data.initEdit}
			starCount={data.starCount}
			viewerStarRkey={data.viewerStarRkey}
		/>
	</Pending>
{/key}
