<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { SPRITES, type SpriteName } from "./sprites";

	const names = Object.keys(SPRITES) as SpriteName[];

	const { Story } = defineMeta({
		title: "Game/Sprites",
		tags: ["autodocs"]
	});
</script>

{#snippet sprite(name: SpriteName, scale: number)}
	{@const def = SPRITES[name]}
	<svg
		width={def.w * scale}
		height={def.h * scale}
		viewBox="0 0 {def.w} {def.h}"
		fill="currentColor"
		xmlns="http://www.w3.org/2000/svg"
		role="img"
		aria-label={name}
	>
		<path fill-rule="evenodd" clip-rule="evenodd" d={def.path} />
	</svg>
{/snippet}

{#snippet scene()}
	<svg
		viewBox="0 0 640 200"
		fill="currentColor"
		xmlns="http://www.w3.org/2000/svg"
		class="w-full"
		role="img"
		aria-label="A running sheep, sheep obstacles, and a night sky"
	>
		<g fill-rule="evenodd" clip-rule="evenodd">
			<path transform="translate(48,24)" d={SPRITES.cloud.path} />
			<path transform="translate(238,16)" d={SPRITES.cloud.path} />
			<path transform="translate(430,38)" d={SPRITES.cloud.path} />
			<path transform="translate(566,20)" d={SPRITES.moon.path} />
			<path transform="translate(150,54)" d={SPRITES.star.path} />
			<path transform="translate(342,30)" d={SPRITES.star.path} />
			<path transform="translate(520,62)" d={SPRITES.star.path} />
			<path transform="translate(40,138)" d={SPRITES.runnerA.path} />
			<path transform="translate(96,138)" d={SPRITES.runnerB.path} />
			<path transform="translate(160,108)" d={SPRITES.runnerJump.path} />
			<path transform="translate(232,140)" d={SPRITES.sheepStanding.path} />
			<path transform="translate(300,148)" d={SPRITES.sheepSleeping.path} />
			<path transform="translate(372,140)" d={SPRITES.sheepStanding.path} />
			<path transform="translate(414,140)" d={SPRITES.sheepStanding.path} />
			<path transform="translate(486,120)" d={SPRITES.sheepStack.path} />
			<path transform="translate(560,138)" d={SPRITES.runnerDead.path} />
		</g>
		<path d="M0 170H640V171H0Z" />
	</svg>
{/snippet}

<Story name="All sprites" asChild>
	<div class="flex flex-wrap items-end gap-8 text-foreground-default">
		{#each names as name (name)}
			<div class="flex flex-col items-start gap-2">
				{@render sprite(name, 3)}
				<div class="flex items-end gap-3">
					{@render sprite(name, 1)}
					<span class="typography-paragraph-mini text-foreground-muted">
						{name} · {SPRITES[name].w}×{SPRITES[name].h}
					</span>
				</div>
			</div>
		{/each}
	</div>
</Story>

<Story name="Actual size" asChild>
	<div class="flex flex-wrap items-end gap-6 text-foreground-default">
		{#each names as name (name)}
			<div class="flex flex-col items-center gap-2">
				{@render sprite(name, 1)}
				<span class="typography-paragraph-mini text-foreground-muted">{name}</span>
			</div>
		{/each}
	</div>
</Story>

<Story name="Scene" asChild>
	<div class="flex flex-col gap-4">
		<div class="rounded-sm bg-background-canvas p-4 text-foreground-default">
			{@render scene()}
		</div>
		<div class="rounded-sm bg-foreground-default p-4 text-background-canvas">
			{@render scene()}
		</div>
	</div>
</Story>
