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
	import PreviewCard from "#lib/components/timeline/PreviewCard.svelte";
	import Button from "#lib/components/ui/Button.svelte";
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
		<PreviewCard title="Finish setting up your account" icon={UserRoundPen}>
			<div class="flex flex-col gap-sm p-sm">
				<p class="typography-paragraph-small text-foreground-muted">
					Add a profile picture, a bio, your emails and an SSH key so people can find you
					and you can push code.
				</p>
				<ErrorAlert label={dismiss.error} />
				<div class="flex flex-wrap items-center gap-xs">
					<Button href={resolve("/welcome")} icon={ArrowRight} iconSide="right">
						Continue setup
					</Button>
					<Button variant="ghost" loading={dismiss.loading} onclick={() => dismiss.run()}>
						Don't ask again
					</Button>
				</div>
			</div>
		</PreviewCard>
	</div>
{/if}
