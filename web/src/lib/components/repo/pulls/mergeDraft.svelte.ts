import type { Did } from "#lib/api/syntax.ts";
import type { $input as MergeCommitInput } from "#lib/api/lexicons/types/org/tangled/temp/git/mergeCommit.ts";

const MERGE_STYLES = ["merge", "rebase", "squash", "manual"] as const;

export type MergeStyle = (typeof MERGE_STYLES)[number];

type MergeChoice = { style: MergeStyle };

const choiceKey = (repo: Did) => `tangled.mergeChoice.${repo}`;

const loadChoice = (repo: Did): MergeChoice | undefined => {
	try {
		const stored: unknown = JSON.parse(localStorage.getItem(choiceKey(repo)) ?? "null");
		if (typeof stored !== "object" || stored === null || !("style" in stored)) return;
		const style = MERGE_STYLES.find((style) => style === stored.style);
		return style && { style };
	} catch {
		return undefined;
	}
};

const saveChoice = (repo: Did, choice: MergeChoice) =>
	localStorage.setItem(choiceKey(repo), JSON.stringify(choice));

export class MergeDraft {
	#chosen = $state<MergeStyle>("rebase");
	mergeMessage = $state("");
	squashMessage = $state("");

	constructor(
		private readonly repo: Did,
		defaultMessage: string,
		readonly blockedReason: () => string | undefined
	) {
		this.#chosen = loadChoice(repo)?.style ?? "rebase";
		this.mergeMessage = defaultMessage;
		this.squashMessage = defaultMessage;
	}

	get style(): MergeStyle {
		return this.blockedReason() ? "manual" : this.#chosen;
	}

	set style(style: MergeStyle) {
		this.#chosen = style;
	}

	confirm(): MergeCommitInput["style"] | "manual" {
		if (!this.blockedReason()) saveChoice(this.repo, { style: this.#chosen });
		switch (this.style) {
			case "rebase":
				return { $type: "org.tangled.temp.git.mergeCommit#mergeStyleRebase" };
			case "merge":
				return {
					$type: "org.tangled.temp.git.mergeCommit#mergeStyleMerge",
					commit: { message: this.mergeMessage }
				};
			case "squash":
				return {
					$type: "org.tangled.temp.git.mergeCommit#mergeStyleSquash",
					commit: { message: this.squashMessage }
				};
			case "manual":
				return "manual";
		}
	}
}
