<script lang="ts">
	import { resolve } from "$app/paths";
	import Cross from "$icon/cross";
	import { formatCount, pluralize } from "#lib/format.ts";
	import { profileIdentifier } from "#lib/api/identity.ts";
	import {
		reactorNames,
		type ReactionGroup,
		type ReactionKind
	} from "#lib/components/reaction/reactions.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Dropdown from "#lib/components/ui/Dropdown.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import User from "#lib/components/ui/User.svelte";

	interface Props {
		reactions: ReactionGroup[];
		viewerDid?: string;
		onremove?: (kind: ReactionKind) => void;
		pending: ReadonlySet<ReactionKind>;
		onopen?: () => void;
	}

	let { reactions, viewerDid, onremove, pending, onopen }: Props = $props();

	const total = $derived(reactions.reduce((sum, group) => sum + group.count, 0));

	const mine = $derived(reactions.filter((group) => group.isReacted));

	const reactors = $derived(
		reactions
			.flatMap((group) =>
				group.users.map((user, index) => ({
					key: `${group.kind}-${user.did}-${index}`,
					kind: group.kind,
					user,
					mine: user.did === viewerDid
				}))
			)
			.toSorted((a, b) => Number(b.mine) - Number(a.mine))
	);

	const title = $derived(
		reactions.map((reaction) => `${reaction.kind} ${reactorNames(reaction)}`).join("\n")
	);
</script>

<Dropdown
	variant="button"
	buttonVariant="ghost"
	size="small"
	label={pluralize(total, "reaction", "reactions")}
	triggerClass={mine.length
		? "bg-background-info-subtle hover:bg-background-info-subtle-hover aria-expanded:bg-background-info-subtle-hover"
		: undefined}
	menuClass="w-80 rounded-[calc(var(--radius-sm)+var(--spacing-xs))] p-none"
	{title}
	onOpenChange={(open) => {
		if (open) onopen?.();
	}}
>
	{#snippet trigger()}
		<span class="flex items-center gap-1 typography-paragraph-large leading-none">
			{#each reactions as reaction (reaction.kind)}
				<span>{reaction.kind}</span>
			{/each}
		</span>
		<span class="typography-paragraph-small leading-none">{formatCount(total)}</span>
	{/snippet}

	<div class="flex flex-col">
		<div class="p-xs">
			<div class="flex min-h-8 flex-wrap items-center justify-between gap-xs ps-sm pe-2xs">
				<p class="shrink-0 typography-paragraph-small font-medium text-foreground-muted">
					{pluralize(total, "reaction", "reactions")}
				</p>
				{#if onremove && mine.length}
					<div class="flex flex-wrap items-center justify-end gap-2xs">
						{#each mine as group (group.kind)}
							<Button
								size="small"
								class="bg-background-inset shadow-none hover:bg-background-muted"
								aria-label={`Remove your ${group.kind} reaction`}
								title={`Remove your ${group.kind} reaction`}
								disabled={pending.has(group.kind)}
								onclick={() => onremove(group.kind)}
							>
								<span class="typography-paragraph-large leading-none"
									>{group.kind}</span
								>
								<Cross class="size-3" />
							</Button>
						{/each}
					</div>
				{/if}
			</div>
		</div>
		<Separator />
		<ul class="flex max-h-72 flex-col overflow-y-auto overscroll-contain p-xs">
			{#each reactors as reactor (reactor.key)}
				{@const path = profileIdentifier(reactor.user.handle, reactor.user.did)}
				<li>
					<a
						href={resolve(`/${path}` as "/")}
						class="flex h-8 w-full items-center gap-sm rounded-sm px-sm text-foreground-default hover:bg-background-subtle"
					>
						<User did={reactor.user.did} handle={reactor.user.handle} class="flex-1" />
						<span class="typography-paragraph-large leading-none">{reactor.kind}</span>
					</a>
				</li>
			{/each}
		</ul>
	</div>
</Dropdown>
