<script lang="ts">
	import "#lib/components/landing/updates/updates.css";
	import type { ResolvedPathname } from "$app/types";
	import { getThread } from "#lib/components/landing/thread/thread.svelte.ts";
	import Container from "#lib/components/landing/ui/Container.svelte";
	import Heading from "#lib/components/landing/ui/Heading.svelte";
	import Section from "#lib/components/landing/ui/Section.svelte";
	import Bluesky from "#lib/components/icons/Bluesky.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import UpdateCard from "#lib/components/landing/updates/UpdateCard.svelte";
	import { TANGLED_BSKY, type Update } from "#lib/components/landing/updates/updates.ts";

	/** The live updates from the page load. */
	let { updates }: { updates: Update[] } = $props();

	const thread = getThread();
</script>

<Section class="ru" id="updates">
	<Container width="rail">
		<div class="ru-head">
			<div class="ru-copy">
				<Heading
					class="gh"
					solid="Recent updates"
					{@attach thread.knot({ id: "updates", label: "Recent updates" })}
				/>
				<p class="ru-lead">The latest and greatest from the Tangled team.</p>
			</div>
			<Button
				size="large"
				class="ru-follow"
				href={TANGLED_BSKY as ResolvedPathname}
				target="_blank"
				rel="noopener noreferrer"
			>
				<Bluesky aria-hidden="true" />
				Follow us <em>@tangled.org</em>
			</Button>
		</div>

		<ul class="ru-row" aria-label="Recent updates from Tangled">
			{#each updates as u (u.id)}
				<li><UpdateCard update={u} /></li>
			{/each}
		</ul>
	</Container>
</Section>
