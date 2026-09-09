<script module lang="ts">
	export interface PullLabel {
		name: string;
		color: string;
	}

	export interface PullPerson {
		did?: string;
		handle?: string;
	}
</script>

<script lang="ts">
	import Pencil from "$icon/pencil";
	import ExternalLink from "$icon/external-link";
	import Button from "$lib/components/ui/Button.svelte";
	import ColorBall from "$lib/components/ui/ColorBall.svelte";
	import CopyButton from "$lib/components/ui/CopyButton.svelte";
	import Tag from "$lib/components/ui/Tag.svelte";
	import User from "$lib/components/ui/User.svelte";
	import Avatar from "$lib/components/ui/Avatar.svelte";

	interface Props {
		uri: string;
		labels?: PullLabel[];
		assignee?: PullPerson;
		participants?: PullPerson[];
		onEditLabels?: () => void;
	}

	let { uri, labels = [], assignee, participants = [], onEditLabels }: Props = $props();

	const baseId = $props.id();
	const labelsHeadingId = `${baseId}-labels`;
	const assigneeHeadingId = `${baseId}-assignee`;
	const participantsHeadingId = `${baseId}-participants`;
	const atUriHeadingId = `${baseId}-at-uri`;
</script>

{#snippet sectionHeading(id: string, title: string)}
	<h3 {id} class="pr-2 typography-paragraph-small font-medium text-foreground-muted">
		{title}
	</h3>
{/snippet}

<div class="flex w-full flex-col items-start gap-4">
	<section class="flex w-full flex-col items-start gap-2">
		<div class="group flex w-full items-center justify-between">
			{@render sectionHeading(labelsHeadingId, "Labels")}
			{#if onEditLabels}
				<div class="opacity-0 transition group-hover:opacity-100 focus-within:opacity-100">
					<Button
						variant="ghost"
						size="mini"
						icon={Pencil}
						aria-label="Edit labels"
						onclick={onEditLabels}
					/>
				</div>
			{/if}
		</div>
		<ul aria-labelledby={labelsHeadingId} class="flex w-full flex-wrap gap-2">
			{#each labels as label (label.name)}
				<li
					class="flex items-center gap-2 rounded-sm border border-border-default bg-background-default px-2 py-0.5"
				>
					<ColorBall color={label.color} size="small" />
					<span class="typography-paragraph-regular">{label.name}</span>
				</li>
			{/each}
		</ul>
	</section>

	<div class="flex w-full flex-wrap items-start gap-4">
		<section class="flex min-w-0 flex-1 flex-col items-start gap-2">
			{@render sectionHeading(assigneeHeadingId, "Assignee")}
			<ul aria-labelledby={assigneeHeadingId} class="flex w-full flex-col gap-2">
				{#if assignee}
					<li
						class="flex items-center gap-2 rounded-sm border border-border-default bg-background-default px-2 py-1"
					>
						<User did={assignee.did} handle={assignee.handle} size="small" link />
					</li>
				{/if}
			</ul>
		</section>

		<section class="flex min-w-0 flex-1 flex-col items-start gap-2">
			{@render sectionHeading(participantsHeadingId, "Participants")}
			<div
				role="group"
				aria-labelledby={participantsHeadingId}
				class="flex w-full items-center"
			>
				{#each participants as participant, i (participant.did ?? participant.handle ?? i)}
					<Avatar
						did={participant.did}
						handle={participant.handle}
						size="small"
						class={i === participants.length - 1 ? "" : "-mr-1.5"}
					/>
				{/each}
			</div>
		</section>

		<section class="flex min-w-0 flex-1 flex-col items-start gap-2">
			<div class="group flex w-full items-center justify-between">
				{@render sectionHeading(atUriHeadingId, "AT URI")}
				<div
					class="flex items-center gap-1 opacity-0 transition group-hover:opacity-100 focus-within:opacity-100"
				>
					<CopyButton value={uri} label="Copy AT URI" size="mini" />
					<Button
						href={uri as "/"}
						variant="ghost"
						size="mini"
						icon={ExternalLink}
						aria-label="Open AT URI"
					/>
				</div>
			</div>
			<Tag
				aria-labelledby={atUriHeadingId}
				size="small"
				class="w-full truncate border-transparent bg-background-subtle py-1 typography-monospace-small"
			>
				{uri}
			</Tag>
		</section>
	</div>
</div>
