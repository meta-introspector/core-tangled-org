import GitMerge from "$icon/git-merge";
import GitPullRequest from "$icon/git-pull-request";
import GitPullRequestClosed from "$icon/git-pull-request-closed";
import type { ChatCue, ChatScript } from "$lib/components/home/chat";
import ShieldDirectDenounce from "$lib/components/icons/ShieldDirectDenounce.svelte";
import ShieldDirectVouch from "$lib/components/icons/ShieldDirectVouch.svelte";

const opened = (actor: string): ChatCue => ({
	at: 300,
	line: {
		kind: "event",
		icon: GitPullRequest,
		actor,
		action: "opened",
		target: "a pull request"
	}
});

export const vouchChats = {
	vouch: {
		contact: "oppi.li",
		label: "A chat: oppi.li opens a pull request and explains how they tracked down the bug, and you merge it and vouch for them.",
		cues: [
			opened("oppi.li"),
			{
				at: 1100,
				line: { kind: "message", side: "sent", text: "nice, how did you track it down?" }
			},
			{
				at: 1800,
				line: {
					kind: "message",
					side: "received",
					text: "bisected it to the cache key change"
				}
			},
			{
				at: 2600,
				line: {
					kind: "event",
					icon: GitMerge,
					actor: "You",
					action: "merged",
					target: "this pull request"
				}
			},
			{
				at: 3400,
				line: {
					kind: "event",
					icon: ShieldDirectVouch,
					actor: "You",
					action: "vouched for",
					target: "oppi.li",
					badge: true
				}
			}
		]
	},
	denounce: {
		contact: "oppi.li",
		label: "A chat: oppi.li opens a pull request, you ask how it fixes the bug, they say they just asked AI, and you close the pull request and denounce them.",
		cues: [
			opened("oppi.li"),
			{
				at: 1100,
				line: { kind: "message", side: "sent", text: "how does this PR fix the bug?" }
			},
			{ at: 1800, line: { kind: "message", side: "received", text: "idk, i just asked AI" } },
			{
				at: 2600,
				line: {
					kind: "event",
					icon: GitPullRequestClosed,
					actor: "You",
					action: "closed",
					target: "this pull request"
				}
			},
			{
				at: 3400,
				line: {
					kind: "event",
					icon: ShieldDirectDenounce,
					actor: "You",
					action: "denounced",
					target: "oppi.li",
					tone: "danger",
					badge: true
				}
			}
		]
	}
} satisfies Record<string, ChatScript>;
