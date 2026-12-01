<script lang="ts" generics="T">
	import type { ComponentProps, Snippet } from "svelte";
	import type { RepoSectionData } from "#lib/api/repoIndex.ts";
	import RepoSection from "#lib/components/repo/RepoSection.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";

	interface Props extends Omit<ComponentProps<typeof RepoSection>, "children"> {
		section: RepoSectionData<T>;
		showLoaded?: (value: T) => boolean;
		desktopOnly?: boolean;
		children: Snippet<[T]>;
	}

	let {
		section,
		showLoaded,
		desktopOnly = false,
		children,
		class: className,
		bodyClass,
		headerClass,
		clamp,
		...props
	}: Props = $props();
	const failed = $derived(section.status === "failed");
</script>

{#if section.status === "failed" || !showLoaded || showLoaded(section.value)}
	<RepoSection
		{...props}
		class={[className, desktopOnly && !failed && "max-md:hidden"]}
		bodyClass={failed ? undefined : bodyClass}
		headerClass={failed ? undefined : headerClass}
		clamp={!failed && clamp}
	>
		{#if section.status === "failed"}
			<ErrorAlert
				label={`Could not load ${props.title.toLowerCase()}. Try again in a moment.`}
			/>
		{:else}
			{@render children(section.value)}
		{/if}
	</RepoSection>
{/if}
