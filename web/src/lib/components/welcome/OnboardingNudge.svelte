<script lang="ts">
	import { resolve } from "$app/paths";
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
		return ctx ? getOnboarding(ctx) : null;
	});

	let hidden = $state(false);
	const dismiss = createAction(async () => {
		const ctx = pocket();
		if (!ctx) throw new Error("Your session is still loading. Try again.");
		await dismissOnboardingNudge(ctx);
		hidden = true;
	});
</script>

{#if showsOnboardingNudge(onboarding.data ?? null) && !hidden}
	<div data-testid="onboardingNudge" class={className}>
		<Card class="flex flex-col gap-sm sm:flex-row sm:items-center sm:justify-between">
			<div class="flex min-w-0 items-start gap-xs">
				<UserRoundPen class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
				<div class="flex min-w-0 flex-col gap-3xs">
					<h2 class="typography-paragraph-regular font-medium text-foreground-default">
						Finish setting up your account
					</h2>
					<p class="typography-paragraph-small text-foreground-muted">
						Pick up where you left off.
					</p>
				</div>
			</div>
			<div class="flex shrink-0 flex-wrap items-center gap-xs sm:justify-end">
				<Button href={resolve("/welcome")} icon={ArrowRight} iconSide="right"
					>Continue</Button
				>
				<Button variant="ghost" loading={dismiss.loading} onclick={() => dismiss.run()}>
					Don't ask again
				</Button>
			</div>
		</Card>
		<ErrorAlert label={dismiss.error} class="mt-xs" />
	</div>
{/if}
