<script lang="ts">
	// page-owned head for pages nested under a layout that already renders
	// <Meta>: same title and description tags without emitting a second
	// og:image, which would sit next to the layout's card in link previews
	interface Props {
		title?: string;
		description?: string;
		type?: "website" | "profile" | "article";
		noindex?: boolean;
	}

	let { title, description, type = "website", noindex = false }: Props = $props();

	const fullTitle = $derived(
		title
			? title.includes("·") || title.includes("&middot;")
				? title
				: `${title} · Tangled`
			: undefined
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
	{#if type}
		<meta property="og:type" content={type} />
	{/if}
	{#if noindex}
		<meta name="robots" content="noindex, nofollow" />
	{/if}
</svelte:head>
