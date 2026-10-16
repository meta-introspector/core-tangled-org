<script lang="ts">
	import ArrowUpRight from "$icon/arrow-up-right";
	import Heart from "$icon/heart";
	import MessageCircle from "$icon/message-circle";
	import Repeat2 from "$icon/repeat-2";
	import LayerCard from "#lib/components/ui/LayerCard.svelte";
	import LayerCardPrimary from "#lib/components/ui/LayerCardPrimary.svelte";
	import LayerCardSecondary from "#lib/components/ui/LayerCardSecondary.svelte";
	import { ago, date, KIND_LABEL, type Update } from "#lib/components/landing/updates/updates.ts";

	/*
	 * One update as a layer card, in four kinds. A social post has its author over the post
	 * and its counts under it; a blog post, changelog entry or announcement has a kind and
	 * date over its copy and a "Read more". The whole card is the link.
	 */

	let { update: u }: { update: Update } = $props();

	const COUNTS = [
		{ icon: Heart, label: "likes" },
		{ icon: Repeat2, label: "reposts" },
		{ icon: MessageCircle, label: "replies" }
	];
</script>

<a
	class="ru-card group"
	data-kind={u.kind}
	// eslint-disable-next-line svelte/no-navigation-without-resolve -- Bluesky and the blog
	href={u.href}
	target="_blank"
	rel="noopener noreferrer"
>
	<LayerCard class="h-full">
		{#if u.kind === "social"}
			<LayerCardSecondary class="gap-xs typography-paragraph-small">
				<img
					class="size-5 shrink-0 rounded-full bg-background-inset"
					src={u.avatar}
					alt=""
					width="20"
					height="20"
					loading="lazy"
				/>
				<b class="truncate font-medium text-foreground-default">{u.name}</b>
				<span class="truncate">@{u.handle}</span>
				<span aria-hidden="true">·</span>
				<time class="shrink-0" datetime={u.at}>{ago(u.at)}</time>
			</LayerCardSecondary>
			<LayerCardPrimary class="ru-body">
				{#if u.text}<p class="ru-text">{u.text}</p>{/if}
				{#if u.image}
					<img class="ru-img" src={u.image.src} alt={u.image.alt} loading="lazy" />
				{:else if u.link}
					<span class="ru-link">
						{#if u.link.thumb}<img src={u.link.thumb} alt="" loading="lazy" />{/if}
						<span class="ru-link-copy">
							<span class="ru-link-host">{u.link.host}</span>
							<span class="ru-link-title">{u.link.title}</span>
							{#if u.link.description}
								<span class="ru-link-desc">{u.link.description}</span>
							{/if}
						</span>
					</span>
				{/if}
			</LayerCardPrimary>
			<LayerCardSecondary class="gap-md typography-paragraph-small">
				{#each u.counts as n, k (k)}
					{@const Icon = COUNTS[k].icon}
					<span class="flex items-center gap-1">
						<Icon class="size-3.5" aria-hidden="true" />{n}<span class="sr-only"
							>{COUNTS[k].label}</span
						>
					</span>
				{/each}
			</LayerCardSecondary>
		{:else}
			<LayerCardSecondary class="gap-xs typography-paragraph-small">
				<span class="font-medium text-foreground-default">{KIND_LABEL[u.kind]}</span>
				{#if u.kind !== "announcement"}
					<span aria-hidden="true">·</span>
					<time datetime={u.at}>{date(u.at)}</time>
				{/if}
			</LayerCardSecondary>
			<LayerCardPrimary class="ru-body">
				{#if u.kind !== "changelog"}
					<h3 class="typography-paragraph-regular font-medium text-foreground-default">
						{u.title}
					</h3>
				{/if}
				{#if u.kind === "blog"}
					{#if u.image}
						<img class="ru-img" src={u.image.src} alt={u.image.alt} loading="lazy" />
					{/if}
					{#if u.summary}<p class="ru-text text-foreground-muted">{u.summary}</p>{/if}
				{:else if u.kind === "changelog"}
					<p class="ru-text">{u.text}</p>
				{:else}
					{#each u.body as para, i (i)}
						<p class="ru-text">
							{#each para.split("`") as part, j (j)}{#if j % 2}<code
										class="typography-monospace-small">{part}</code
									>{:else}{part}{/if}{/each}
						</p>
					{/each}
				{/if}
			</LayerCardPrimary>
			<LayerCardSecondary class="gap-1 typography-paragraph-small">
				Read more <ArrowUpRight class="size-3.5" aria-hidden="true" />
			</LayerCardSecondary>
		{/if}
	</LayerCard>
</a>
