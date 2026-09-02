<script lang="ts">
	import ArrowRight from "$icon/arrow-right";
	import Button from "$lib/components/ui/Button.svelte";
	import Input from "$lib/components/ui/Input.svelte";
</script>

{#snippet signupForm(label: string, showArrow: boolean, formClass: string)}
	<form class={formClass} method="get" action="/signup">
		<Input
			type="email"
			name="id"
			size="large"
			required
			label="Email"
			placeholder="Enter your email"
			class="min-w-0 flex-1"
		/>
		<Button
			type="submit"
			variant="primary"
			size="large"
			insetShadow={true}
			icon={showArrow ? ArrowRight : undefined}
			iconSide="right"
		>
			{label}
		</Button>
	</form>
{/snippet}

<section class="overflow-hidden px-4 pt-28 pb-24 md:px-6 md:pt-36 md:pb-32">
	<div class="mx-auto grid max-w-7xl grid-cols-1 items-center gap-12 md:grid-cols-[3fr_2fr]">
		<h1 class="text-5xl font-bold text-foreground-default md:text-6xl lg:text-8xl">
			tightly-knit<br />social coding.
		</h1>

		<div class="max-w-2xl space-y-6 text-xl text-foreground-default">
			<p>The next-generation social coding platform.</p>
			<p>
				We envision a place where developers have ownership of their code, communities can
				freely self-govern and most importantly, coding can be social and fun again.
			</p>
			{@render signupForm("Join now", true, "flex max-w-lg gap-2")}
		</div>
	</div>
</section>

<section class="px-6 py-28 md:py-40">
	<div class="mx-auto flex max-w-3xl flex-col items-center text-center">
		<h2 class="text-5xl font-bold text-foreground-default md:text-6xl">Stay in the loop</h2>
		<p class="mt-6 max-w-2xl typography-heading-4 leading-8 font-normal text-foreground-muted">
			We've got a newsletter. Punch in your email to stay updated on what we're shipping at
			Tangled.
		</p>
		{@render signupForm("Subscribe", false, "mt-8 flex w-full max-w-lg gap-2")}
	</div>
</section>
