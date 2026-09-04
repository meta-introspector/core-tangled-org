<script lang="ts">
	interface Props {
		title?: string;
		description?: string;
		canonical?: string;
		type?: "website" | "profile" | "article";
		card?: "summary" | "summary_large_image";
		noindex?: boolean;
		jsonLd?: Record<string, unknown> | Array<Record<string, unknown>>;
	}

	let {
		title,
		description,
		canonical,
		type = "website",
		card = "summary",
		noindex = false,
		jsonLd
	}: Props = $props();

	const fullTitle = $derived(
		title
			? title.includes("·") || title.includes("&middot;")
				? title
				: `${title} · Tangled`
			: undefined
	);

	const schemas = $derived(
		jsonLd ? (Array.isArray(jsonLd) ? jsonLd : [jsonLd]) : []
	);
</script>

<svelte:head>
	{#if fullTitle}
		<title>{fullTitle}</title>
		<meta property="og:title" content={fullTitle} />
		<meta name="twitter:title" content={fullTitle} />
	{/if}
	{#if description}
		<meta name="description" content={description} />
		<meta property="og:description" content={description} />
		<meta name="twitter:description" content={description} />
	{/if}
	{#if canonical}
		<link rel="canonical" href={canonical} />
		<meta property="og:url" content={canonical} />
	{/if}
	{#if type}
		<meta property="og:type" content={type} />
	{/if}
	{#if card}
		<meta name="twitter:card" content={card} />
	{/if}
	{#if noindex}
		<meta name="robots" content="noindex, nofollow" />
	{/if}
	{#each schemas as schema}
		{@html `<script type="application/ld+json">${JSON.stringify(schema)}<` + `/script>`}
	{/each}
</svelte:head>
