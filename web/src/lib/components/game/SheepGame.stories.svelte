<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import SheepGame from "./SheepGame.svelte";

	const { Story } = defineMeta({
		title: "Game/SheepGame",
		component: SheepGame,
		tags: ["autodocs"],
		argTypes: {
			debugPhase: {
				control: "select",
				options: [undefined, "night-idle", "dead"]
			}
		}
	});
</script>

<Story name="Idle" asChild>
	<div class="max-w-2xl">
		<SheepGame />
	</div>
</Story>

<Story name="WithErrorOverlay" asChild>
	<div class="max-w-2xl">
		<SheepGame>
			<span
				aria-hidden="true"
				class="absolute top-4 left-8 font-mono text-7xl leading-none font-bold text-foreground-default/15 group-[.night]:text-background-canvas/25"
			>
				404
			</span>
		</SheepGame>
	</div>
</Story>

<Story name="Night" asChild>
	<div class="max-w-2xl">
		<SheepGame debugPhase="night-idle" />
	</div>
</Story>

<Story name="GameOver" asChild>
	<div class="max-w-2xl">
		<SheepGame debugPhase="dead" />
	</div>
</Story>
