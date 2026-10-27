<script lang="ts">
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import ArrowRight from "$icon/arrow-right";
	import UserRoundPen from "$icon/user-round-pen";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import {
		dismissOnboardingNudge,
		getOnboarding,
		showsOnboardingNudge
	} from "#lib/api/preferences.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { rememberNudge } from "#lib/auth/onboarding.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";

	let { class: className }: { class?: string } = $props();

	const auth = getAuth();
	const pocket = () => {
		const agent = auth.agent;
		return agent ? createBobbinClient({ serviceUrl: auth.bobbinUrl, agent }) : null;
	};

	const onboarding = createLoad(async () => {
		const ctx = pocket();
		const did = auth.currentDid;
		if (!ctx) return undefined;
		const state = await getOnboarding(ctx);
		rememberNudge(did, state);
		return state;
	});
	const shown = $derived(
		onboarding.data === undefined
			? page.data.onboardingNudge === true
			: showsOnboardingNudge(onboarding.data)
	);

	let hidden = $state(false);
	const dismiss = createAction(async () => {
		const ctx = pocket();
		if (!ctx) throw new Error("Your session is still loading. Try again.");
		rememberNudge(auth.currentDid, await dismissOnboardingNudge(ctx));
		hidden = true;
	});
</script>

{#if shown && !hidden}
	<div data-testid="onboardingNudge" class={["@container", className]}>
		<Card
			class="flex flex-col gap-sm @compact:flex-row @compact:items-center @compact:justify-between"
		>
			<div class="flex min-w-0 flex-col gap-2xs">
				<h2
					class="flex items-center gap-xs typography-paragraph-regular font-medium text-foreground-default"
				>
					<UserRoundPen class="size-4 shrink-0" aria-hidden="true" />
					Finish setting up your account
				</h2>
				<p class="typography-paragraph-small text-foreground-muted">
					Pick up where you left off.
				</p>
			</div>
			<div class="flex shrink-0 flex-wrap items-center justify-end gap-xs">
				<Button variant="ghost" loading={dismiss.loading} onclick={() => dismiss.run()}>
					Don't ask again
				</Button>
				<Button href={resolve("/welcome")} icon={ArrowRight} iconSide="right"
					>Continue</Button
				>
			</div>
		</Card>
		<ErrorAlert label={dismiss.error} class="mt-xs" />
	</div>
{/if}
