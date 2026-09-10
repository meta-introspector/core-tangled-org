<script module lang="ts">
	import type { ResolvedPathname } from "$app/types";

	export interface Label {
		name: string;
		color: string;
		href?: ResolvedPathname;
	}

	export interface Person {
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
	import Link from "$lib/components/ui/Link.svelte";
	import ProfilePopover from "$lib/components/profile/ProfilePopover.svelte";
	import Combobox from "$lib/components/ui/Combobox.svelte";
	import type { SelectOption } from "$lib/components/ui/selectField";

	interface Props {
		uri: string;
		direction?: "horizontal" | "vertical";
		labels?: Label[];
		assignee?: Person;
		participants?: Person[];
		canEdit?: boolean;
		allLabels?: Label[];
		assigneeOptions?: Person[];
		onLabelsChange?: (names: string[]) => void;
		onAssigneeChange?: (did: string) => void;
	}

	let {
		uri,
		direction = "horizontal",
		labels = [],
		assignee,
		participants = [],
		canEdit = false,
		allLabels = [],
		assigneeOptions = [],
		onLabelsChange,
		onAssigneeChange
	}: Props = $props();

	const pickedLabels = $derived(labels.map((label) => label.name));

	const labelOptions = $derived<SelectOption[]>(
		allLabels.map((label) => ({ value: label.name, label: label.name }))
	);

	const labelColors = $derived(new Map(allLabels.map((label) => [label.name, label.color])));

	const assigneeChoices = $derived<SelectOption[]>(
		assigneeOptions
			.filter((person) => person.did !== undefined)
			.map((person) => ({
				value: person.did ?? "",
				label: person.handle ?? person.did ?? ""
			}))
	);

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

{#snippet labelBall(label: Label)}
	<ColorBall color={label.color} size="small" />
	<span class="typography-paragraph-regular">{label.name}</span>
{/snippet}

{#if direction === "vertical"}
	<aside class="flex flex-col gap-6 typography-paragraph-small text-foreground-subtle">
		<div>TODO: label panel</div>
	</aside>
{:else}
	<div class="flex w-full flex-col items-start gap-4">
		<section class="flex w-full flex-col items-start gap-2">
			<div class="group flex w-full items-center justify-between">
				{@render sectionHeading(labelsHeadingId, "Labels")}
				{#if canEdit}
					<Combobox
						multiple
						align="right"
						options={labelOptions}
						values={pickedLabels}
						onToggle={(name) =>
							onLabelsChange?.(
								pickedLabels.includes(name)
									? pickedLabels.filter((picked) => picked !== name)
									: [...pickedLabels, name]
							)}
						label="Labels"
						placeholder="Select labels"
						searchPlaceholder="Filter labels…"
						emptyLabel="No labels"
						class="w-auto"
					>
						{#snippet trigger({ props })}
							<div
								class="opacity-0 transition group-hover:opacity-100 focus-within:opacity-100"
							>
								<Button
									{...props}
									variant="ghost"
									size="mini"
									icon={Pencil}
									aria-label="Edit labels"
								/>
							</div>
						{/snippet}
						{#snippet option(choice)}
							<ColorBall color={labelColors.get(choice.value) ?? ""} size="small" />
							<span class="min-w-0 flex-1 truncate"
								>{choice.label ?? choice.value}</span
							>
						{/snippet}
					</Combobox>
				{/if}
			</div>
			<ul aria-labelledby={labelsHeadingId} class="flex w-full flex-wrap gap-2">
				{#each labels as label (label.name)}
					<li class="flex">
						{#if label.href}
							<Link
								href={label.href}
								variant="inherit"
								class="flex items-center gap-2 rounded-sm border border-border-default bg-background-default px-2 py-0.5 hover:bg-background-subtle hover:no-underline"
							>
								{@render labelBall(label)}
							</Link>
						{:else}
							<span
								class="flex items-center gap-2 rounded-sm border border-border-default bg-background-default px-2 py-0.5"
							>
								{@render labelBall(label)}
							</span>
						{/if}
					</li>
				{/each}
			</ul>
		</section>

		<div class="flex w-full flex-wrap items-start gap-4">
			<section class="group flex min-w-28 flex-none flex-col items-start gap-2">
				<div class="flex w-full items-center justify-between">
					{@render sectionHeading(assigneeHeadingId, "Assignee")}
					{#if canEdit}
						<Combobox
							align="right"
							options={assigneeChoices}
							value={assignee?.did ?? ""}
							onSelect={(did) => onAssigneeChange?.(did)}
							label="Assignee"
							placeholder="Select an assignee"
							searchPlaceholder="Filter people…"
							emptyLabel="No people"
							class="w-auto"
						>
							{#snippet trigger({ props })}
								<div
									class="opacity-0 transition group-hover:opacity-100 focus-within:opacity-100"
								>
									<Button
										{...props}
										variant="ghost"
										size="mini"
										icon={Pencil}
										aria-label="Change assignee"
									/>
								</div>
							{/snippet}
						</Combobox>
					{/if}
				</div>
				<ul aria-labelledby={assigneeHeadingId} class="flex w-full flex-col gap-2">
					{#if assignee}
						<li
							class="flex items-center gap-2 rounded-sm border border-border-default bg-background-default px-2 py-1"
						>
							{#if assignee.did}
								<ProfilePopover did={assignee.did}>
									<User
										did={assignee.did}
										handle={assignee.handle}
										size="small"
										link
									/>
								</ProfilePopover>
							{:else}
								<User handle={assignee.handle} size="small" link />
							{/if}
						</li>
					{/if}
				</ul>
			</section>

			<section class="flex min-w-28 flex-none flex-col items-start gap-2">
				{@render sectionHeading(participantsHeadingId, "Participants")}
				<div
					role="group"
					aria-labelledby={participantsHeadingId}
					class="flex w-full items-center border border-transparent py-1"
				>
					{#each participants as participant, i (participant.did ?? participant.handle ?? i)}
						{@const spacing = i === participants.length - 1 ? "" : "-mr-1.5"}
						{#if participant.did}
							<ProfilePopover did={participant.did} class={spacing}>
								<Avatar
									did={participant.did}
									handle={participant.handle}
									size="large"
									class="cursor-pointer"
								/>
							</ProfilePopover>
						{:else}
							<Avatar handle={participant.handle} size="large" class={spacing} />
						{/if}
					{/each}
				</div>
			</section>

			<section class="group flex min-w-28 flex-1 flex-col items-start gap-2">
				<div class="flex w-full items-center justify-between">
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
					class="max-w-full truncate border-transparent bg-background-subtle py-1 typography-monospace-regular"
				>
					{uri}
				</Tag>
			</section>
		</div>
	</div>
{/if}
