export const themeHooks = [
	{
		name: "tngl-topbar",
		description: "Main navigation bar.",
		properties: ["--color-background-default"],
		owners: ["lib/components/shell/Topbar.svelte"]
	},
	{
		name: "tngl-repo-header",
		description: "Repository title, description and actions.",
		properties: ["--color-foreground-default", "--color-foreground-muted"],
		owners: ["lib/components/repo/RepoHeader.svelte"]
	},
	{
		name: "tngl-profile-overview",
		description: "User profile overview, including the bio and activity chart.",
		properties: ["--color-foreground-default", "--color-background-subtle"],
		owners: ["lib/components/profile/UserProfileChrome.svelte"]
	},
	{
		name: "tngl-card",
		description: "Card surface or the frame of a layered card.",
		properties: ["--color-background-default", "--color-border-default", "--radius-md"],
		owners: ["lib/components/ui/Card.svelte", "lib/components/ui/LayerCard.svelte"]
	},
	{
		name: "tngl-comment",
		description: "A top-level comment or reply in a discussion thread.",
		properties: [
			"--color-background-default",
			"--color-foreground-default",
			"--color-foreground-muted",
			"--color-border-default"
		],
		owners: ["lib/components/comment/Comment.svelte"]
	},
	{
		name: "tngl-comment-reply",
		description: "A reply within a discussion thread.",
		properties: ["--color-foreground-muted", "--color-foreground-default"],
		owners: ["lib/components/comment/Comment.svelte"]
	},
	{
		name: "tngl-button",
		description: "Shared button control, including links styled as buttons.",
		properties: ["--radius-md", "--color-border-focus"],
		owners: ["lib/components/ui/Button.svelte"]
	},
	{
		name: "tngl-badge",
		description: "Tag or ticket status pill.",
		properties: ["color"],
		owners: [
			"lib/components/ui/Tag.svelte",
			"lib/components/repo/tickets/TicketStatePill.svelte"
		]
	},
	{
		name: "tngl-input",
		description: "Text field shell, including tag and ticket query inputs.",
		properties: [
			"--color-background-default",
			"--color-foreground-default",
			"--color-foreground-placeholder",
			"--color-border-focus"
		],
		owners: ["lib/components/ui/inputField.ts"]
	},
	{
		name: "tngl-file-tree",
		description: "Repository file listing or the changed-files tree beside a diff.",
		properties: ["--color-foreground-muted"],
		owners: ["lib/components/repo/FileTree.svelte", "lib/components/repo/DiffFileTree.svelte"]
	},
	{
		name: "tngl-diff",
		description: "Diff viewer including its toolbar and file list.",
		properties: ["--color-background-default"],
		owners: ["lib/components/repo/DiffView.svelte"]
	},
	{
		name: "tngl-code",
		description: "Highlighted file viewer. Use Pierre token variables inside this scope.",
		properties: [
			"--diffs-foreground",
			"--diffs-token-keyword",
			"--diffs-token-string",
			"--diffs-token-comment",
			"--diffs-token-function"
		],
		owners: ["lib/components/repo/PierreFile.svelte", "lib/components/repo/DiffCodeView.svelte"]
	},
	{
		name: "tngl-markdown",
		description: "Rendered Markdown content.",
		properties: [
			"--color-foreground-default",
			"--color-foreground-link-default",
			"--color-border-default"
		],
		owners: ["lib/components/ui/Markup.svelte"]
	},
	{
		name: "tngl-timeline",
		description: "Activity feed entries.",
		properties: ["--color-foreground-muted", "--spacing-md"],
		owners: ["lib/components/timeline/Timeline.svelte"]
	},
	{
		name: "tngl-modal",
		description: "Open dialog or mobile sheet panel.",
		properties: [
			"--color-background-default",
			"--color-foreground-default",
			"--color-foreground-muted",
			"--radius-xl"
		],
		owners: ["lib/components/ui/Modal.svelte"]
	},
	{
		name: "tngl-user",
		description: "User identity, including its avatar and handle.",
		properties: ["--color-foreground-default"],
		owners: ["lib/components/ui/User.svelte"]
	},
	{
		name: "tngl-user-handle",
		description: "Handle or author name.",
		properties: ["color"],
		owners: ["lib/components/ui/User.svelte"]
	},
	{
		name: "tngl-avatar",
		description: "Avatar frame and fallback.",
		properties: ["--color-border-default", "border-radius"],
		owners: ["lib/components/ui/Avatar.svelte"]
	},
	{
		name: "tngl-time",
		description: "Relative timestamp.",
		properties: ["color"],
		owners: ["lib/components/ui/TimeAgo.svelte"]
	},
	{
		name: "tngl-link",
		description: "Shared text link or link-style action.",
		properties: ["color"],
		owners: ["lib/components/ui/Link.svelte"]
	},
	{
		name: "tngl-tab",
		description: "Navigation tab.",
		properties: ["--color-foreground-default"],
		owners: ["lib/components/ui/Tabs.svelte"]
	},
	{
		name: "tngl-repo-section",
		description: "One panel within the repository index.",
		properties: ["--spacing-md"],
		owners: ["lib/components/repo/RepoSection.svelte"]
	},
	{
		name: "tngl-section-title",
		description: "Panel heading or its compact link.",
		properties: ["--color-foreground-default"],
		owners: ["lib/components/repo/PanelHeader.svelte"]
	},
	{
		name: "tngl-file-row",
		description: "File, directory or submodule row in the repository tree.",
		properties: ["--color-foreground-default"],
		owners: ["lib/components/repo/FileTree.svelte"]
	},
	{
		name: "tngl-commit",
		description: "Commit in a list or log.",
		properties: ["--color-foreground-muted"],
		owners: ["lib/components/repo/CommitCard.svelte", "lib/components/repo/CommitRow.svelte"]
	},
	{
		name: "tngl-commit-subject",
		description: "Commit subject line.",
		properties: ["--color-foreground-default"],
		owners: ["lib/components/repo/CommitSubject.svelte", "lib/components/repo/CommitRow.svelte"]
	},
	{
		name: "tngl-branch-row",
		description: "Branch summary in the repository index.",
		properties: ["--color-foreground-default"],
		owners: ["lib/components/repo/BranchList.svelte"]
	},
	{
		name: "tngl-tag-row",
		description: "Tag summary in the repository index.",
		properties: ["--color-foreground-default"],
		owners: ["lib/components/repo/TagList.svelte"]
	},
	{
		name: "tngl-language-row",
		description: "Language name, share and usage bar.",
		properties: ["--color-foreground-default", "--color-background-inset"],
		owners: ["lib/components/repo/LanguageList.svelte"]
	},
	{
		name: "tngl-repo-toolbar",
		description: "Branch selection, search and clone controls.",
		properties: ["--spacing-sm"],
		owners: ["lib/components/repo/RepoToolbar.svelte"]
	},
	{
		name: "tngl-select",
		description: "Native select or rich selection trigger.",
		properties: [
			"--color-background-default",
			"--color-foreground-default",
			"--color-border-focus"
		],
		owners: ["lib/components/ui/Select.svelte", "lib/components/ui/Combobox.svelte"]
	},
	{
		name: "tngl-menu-trigger",
		description: "Button that opens a dropdown menu.",
		properties: ["--color-foreground-default", "--btn-radius"],
		owners: ["lib/components/ui/Dropdown.svelte"]
	},
	{
		name: "tngl-menu",
		description: "Dropdown menu or combobox panel.",
		properties: ["--color-background-default", "--radius-md"],
		owners: ["lib/components/ui/Dropdown.svelte", "lib/components/ui/Combobox.svelte"]
	},
	{
		name: "tngl-menu-item",
		description: "Action in a dropdown menu or option in a combobox.",
		properties: ["color", "--color-background-subtle"],
		owners: ["lib/components/ui/DropdownItem.svelte", "lib/components/ui/Combobox.svelte"]
	},
	{
		name: "tngl-discussion-panel",
		description: "Full-height pull request comments sidebar.",
		properties: ["--color-background-default", "--color-border-default"],
		owners: ["routes/[handle]/[repo]/pulls/[rkey]/[version]/[[range]]/PullViewPage.svelte"]
	},
	{
		name: "tngl-discussion-header",
		description: "Pull request comments toolbar.",
		properties: ["color", "--color-border-default"],
		owners: ["routes/[handle]/[repo]/pulls/[rkey]/[version]/[[range]]/PullViewPage.svelte"]
	},
	{
		name: "tngl-review-round",
		description: "Comments grouped under a pull request version.",
		properties: ["--color-foreground-subtle", "--spacing-xs"],
		owners: ["lib/components/repo/pulls/PullDiscussion.svelte"]
	},
	{
		name: "tngl-review-comment",
		description: "A pull request review comment.",
		properties: ["--color-foreground-default", "--color-foreground-muted"],
		owners: ["lib/components/repo/pulls/PullReviewComment.svelte"]
	}
];
