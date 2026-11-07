<script module lang="ts">
	import { tv } from "tailwind-variants";

	export const pipelineEmptyState = tv({
		slots: {
			root: "flex flex-col items-center gap-xl px-xl py-4xl text-center",
			icon: "size-16 text-foreground-disabled",
			intro: "flex flex-col gap-xs",
			heading: "typography-paragraph-large text-foreground-subtle",
			body: "max-w-compact typography-paragraph-small text-foreground-muted",
			steps: "flex max-w-compact flex-col gap-sm text-left",
			step: "flex items-start gap-sm",
			stepBody:
				"flex flex-col items-start gap-xs typography-paragraph-small text-foreground-muted"
		}
	});
</script>

<script lang="ts">
	import { resolve } from "$app/paths";
	import { getAuth } from "#lib/auth.svelte.ts";
	import Layers2 from "$icon/layers-2";
	import Button from "#lib/components/ui/Button.svelte";
	import StepMarker from "#lib/components/ui/StepMarker.svelte";
	import type { Snippet } from "svelte";

	interface Props {
		ownerHandle: string;
		ownerDid: string;
		repoName: string;
	}

	let { ownerHandle, ownerDid, repoName }: Props = $props();

	const auth = getAuth();
	const isOwner = $derived(auth?.currentDid === ownerDid);
	const settingsHref = $derived(resolve(`/${ownerHandle}/${repoName}/settings/pipelines` as "/"));
	const classes = pipelineEmptyState();
</script>

{#snippet step(index: number, body: Snippet)}
	<li class={classes.step()}>
		<StepMarker class="shrink-0">{index}</StepMarker>
		<span class={classes.stepBody()}>{@render body()}</span>
	</li>
{/snippet}

<div class={classes.root()}>
	<Layers2 class={classes.icon()} aria-hidden="true" />

	<div class={classes.intro()}>
		<p class={classes.heading()}>No pipelines have been run yet.</p>
		{#if isOwner}
			<p class={classes.body()}>Get started by configuring CI/CD for this repository.</p>
		{/if}
	</div>

	{#if isOwner}
		<ol class={classes.steps()}>
			{@render step(1, spindle)}
			{@render step(2, configure)}
			{@render step(3, trigger)}
		</ol>
	{/if}
</div>

{#snippet spindle()}
	<span>Choose a spindle in your repository settings</span>
	<Button href={settingsHref} size="small">Pipeline settings</Button>
{/snippet}

{#snippet configure()}
	<span>Configure your CI/CD pipeline</span>
	<Button href="https://docs.tangled.org/spindles/workflows/#pipelines" size="small">
		Pipeline docs
	</Button>
{/snippet}

{#snippet trigger()}
	Trigger a workflow with a push or pull request
{/snippet}
