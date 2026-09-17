<script lang="ts">
	import { onDestroy } from "svelte";
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import X from "$icon/x";
	import OrganizationFinishStep from "$lib/components/organization/welcome/OrganizationFinishStep.svelte";
	import OrganizationProfileStep, {
		type OrganizationProfileDraft
	} from "$lib/components/organization/welcome/OrganizationProfileStep.svelte";
	import OrganizationRepositoryStep from "$lib/components/organization/welcome/OrganizationRepositoryStep.svelte";
	import { organizationRepoSuggestions } from "$lib/components/profile/organization/mock";
	import Meta from "$lib/components/seo/Meta.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import Logo from "$lib/components/ui/Logo.svelte";
	import WelcomeCard from "$lib/components/welcome/WelcomeCard.svelte";

	const ORGANIZATION_STEPS = [
		{ key: "profile", label: "Profile" },
		{ key: "repository", label: "Repository" },
		{ key: "finish", label: "Finish" }
	] as const;
	const LAST = ORGANIZATION_STEPS.length - 1;

	const handle = $derived(decodeURIComponent(page.params.handle ?? ""));

	const draft = $state<OrganizationProfileDraft>({
		description: "",
		website: "",
		bluesky: "",
		avatarFile: null
	});
	let queued = $state<string[]>([]);
	let step = $state(0);
	let furthest = $state(0);
	let direction = $state(1);

	const profileComplete = $derived(
		draft.avatarFile !== null &&
			[draft.description, draft.website, draft.bluesky].every((value) => value.trim() !== "")
	);
	const nextReady = $derived([profileComplete, queued.length > 0, true][step] ?? false);

	const go = (to: number) => {
		if (to < 0 || to > LAST) return;
		direction = to > step ? 1 : -1;
		step = to;
		furthest = Math.max(furthest, to);
	};

	const leave = () => goto(resolve(`/${handle}` as "/"));

	onDestroy(() => {
		if (draft.avatarPreview) URL.revokeObjectURL(draft.avatarPreview);
	});
</script>

<Meta noindex title="Welcome" />

<div class="flex min-h-screen w-full items-start justify-center px-4 pt-16 pb-8">
	<main class="w-full max-w-3xl">
		<h1 class="mb-8 flex place-content-center">
			<Logo wordmark class="h-10" />
		</h1>

		<WelcomeCard
			steps={ORGANIZATION_STEPS}
			{step}
			{furthest}
			{direction}
			{nextReady}
			onBack={() => go(step - 1)}
			onNext={() => (step === LAST ? void leave() : go(step + 1))}
			onSelect={(index) => go(index)}
		>
			{#snippet children(current)}
				{#if current === 0}
					<OrganizationProfileStep {draft} {handle} />
				{:else if current === 1}
					<OrganizationRepositoryStep
						suggestions={organizationRepoSuggestions}
						bind:queued
					/>
				{:else}
					<OrganizationFinishStep {handle} />
				{/if}
			{/snippet}
		</WelcomeCard>

		{#if step < LAST}
			<div class="mt-4 flex justify-center">
				<Button variant="ghost" icon={X} onclick={() => void leave()}>Skip for now</Button>
			</div>
		{/if}
	</main>
</div>
