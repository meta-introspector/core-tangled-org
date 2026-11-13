<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { fn } from "storybook/test";
	import NotificationList from "#lib/components/notifications/NotificationList.svelte";
	import { notificationCategory } from "#lib/components/notifications/notification.ts";
	import { notifications } from "#lib/components/notifications/mock.ts";
	import type {
		NotificationSummary,
		NotificationType
	} from "#lib/components/notifications/types.ts";

	const work = notifications.filter((n) => notificationCategory(n.type) === "work");
	const social = notifications.filter((n) => notificationCategory(n.type) === "social");

	const person = (handle: string) =>
		({
			did: `did:plc:${handle.replace(/[^a-z0-9]/g, "").slice(0, 24)}`,
			handle
		}) as NotificationSummary["actor"];

	const core = { ownerHandle: "tangled.org", name: "core" };

	const row = (
		index: number,
		type: NotificationType,
		handle: string,
		read: boolean,
		subject?: { kind: "issue" | "pull"; number: string; title: string },
		repo: NotificationSummary["repo"] = core
	): NotificationSummary => ({
		uri: `at://did:plc:inbox/notif/${index}`,
		id: index,
		type,
		read,
		createdAt: new Date(Date.UTC(2026, 10, 13, 12) - index * 47 * 60_000).toISOString(),
		actor: person(handle),
		repo: type === "followed" ? undefined : repo,
		subject: subject && {
			...subject,
			uri: `at://did:plc:inbox/sh.tangled.repo.${subject.kind}/${subject.number}`
		}
	});

	const workInbox: NotificationSummary[] = [
		row(1, "pull_commented", "oppi.li", false, {
			kind: "pull",
			number: "4743",
			title: "PR diff view improvements"
		}),
		row(2, "issue_commented", "anirudh.fi", false, {
			kind: "issue",
			number: "4756",
			title: "web: open graph metadata exposes raw markdown in descriptions"
		}),
		row(3, "user_mentioned", "boltless.me", false, {
			kind: "pull",
			number: "4738",
			title: "knot2/config: add default value for lfs.store and document it"
		}),
		row(4, "pull_merged", "oppi.li", true, {
			kind: "pull",
			number: "4731",
			title: "appview: paginate the repo index by commit date"
		}),
		row(5, "issue_assigned", "anirudh.fi", true, {
			kind: "issue",
			number: "4719",
			title: "Feature: Private Branches"
		}),
		row(6, "pull_created", "dunkirk.sh", true, {
			kind: "pull",
			number: "4712",
			title: "spindle: stream workflow logs over websockets"
		}),
		row(7, "issue_closed", "boltless.me", true, {
			kind: "issue",
			number: "4698",
			title: "pipelines page 500s when a workflow has no steps"
		}),
		row(8, "pull_commented", "andrey.nering.dev", true, {
			kind: "pull",
			number: "4690",
			title: "web/components: match file names in the diff search"
		}),
		row(9, "issue_created", "mcginleyr1.tngl.sh", true, {
			kind: "issue",
			number: "4684",
			title: "Clone over SSH fails for repositories on a self-hosted knot"
		}),
		row(10, "pull_closed", "lishaduck.dev", true, {
			kind: "pull",
			number: "4677",
			title: "knot2: requestcrawl only after server is live serving"
		}),
		row(11, "issue_reopen", "dhawos.dev", true, {
			kind: "issue",
			number: "4665",
			title: "Star button does not update the count until refresh"
		}),
		row(12, "pull_assigned", "oppi.li", true, {
			kind: "pull",
			number: "4659",
			title: "web/ui: size dropdown menus to the viewport on open"
		})
	];

	const socialInbox: NotificationSummary[] = [
		row(13, "repo_starred", "software-siemav.tngl.sh", false),
		row(14, "followed", "andreijiroh.dev", false),
		row(15, "repo_starred", "greyhoundforty.bsky.social", true),
		row(16, "followed", "cassidyjames.com", true),
		row(17, "repo_starred", "ijadux2.tngl.sh", true),
		row(18, "repo_starred", "andrey.nering.dev", true),
		row(19, "followed", "mitchellh.com", true),
		row(20, "repo_starred", "nalenz.org", true)
	];

	const { Story } = defineMeta({
		title: "Notifications/NotificationList",
		component: NotificationList,
		tags: ["autodocs"],
		args: { notifications, onToggleRead: fn() },
		parameters: { auth: true }
	});
</script>

<Story name="Default" args={{ notifications }} />

<Story
	name="Work column"
	args={{ notifications: work, title: "work", unreadCount: work.filter((n) => !n.read).length }}
/>

<Story
	name="Social column"
	args={{
		notifications: social,
		title: "social",
		unreadCount: social.filter((n) => !n.read).length
	}}
/>

<Story name="Empty inbox" args={{ notifications: [], readFilter: "inbox" }} />

<Story name="Empty unread" args={{ notifications: [], readFilter: "unread" }} />

<Story
	name="Skeleton fixture"
	args={{ notifications: workInbox, title: "work", unreadCount: 3 }}
	parameters={{
		bones: {
			class: "w-full max-w-120"
		}
	}}
>
	{#snippet template(args)}
		<NotificationList {...args} />
	{/snippet}
</Story>

<Story
	name="Social skeleton fixture"
	args={{ notifications: socialInbox, title: "social", unreadCount: 2 }}
	parameters={{
		bones: {
			class: "w-full max-w-120"
		}
	}}
>
	{#snippet template(args)}
		<NotificationList {...args} />
	{/snippet}
</Story>

<Story
	name="Plain skeleton fixture"
	args={{ notifications: [...workInbox, ...socialInbox] }}
	parameters={{
		bones: {
			class: "w-full"
		}
	}}
>
	{#snippet template(args)}
		<NotificationList {...args} />
	{/snippet}
</Story>

<Story name="Loading two-column">
	{#snippet template()}
		<div class="mx-auto hidden max-w-page p-md md:grid md:grid-cols-2 md:gap-xl">
			<NotificationList loading={true} title="work" />
			<NotificationList loading={true} title="social" />
		</div>
	{/snippet}
</Story>

<style>
	:global([data-notification] a::after) {
		display: none !important;
	}
</style>
