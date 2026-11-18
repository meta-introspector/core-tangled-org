import { describe, expect, it } from "vitest";
import { matchCommands, SLASH_COMMANDS } from "#lib/components/ui/markdownTools.ts";

const labels = (query: string) => matchCommands(SLASH_COMMANDS, query).map((tool) => tool.label);

describe("matchCommands", () => {
	it("lists every command for an empty query", () => {
		expect(labels("")).toHaveLength(SLASH_COMMANDS.length);
	});

	it("matches the start of any word, ignoring case", () => {
		expect(labels("Num")).toEqual(["Numbered list"]);
		expect(labels("list")).toEqual(["Bulleted list", "Numbered list", "Task list"]);
	});

	it("matches a label typed without its spaces", () => {
		expect(labels("codeb")).toEqual(["Code block"]);
		expect(labels("heading2")).toEqual(["Heading 2"]);
	});

	it("matches aliases", () => {
		expect(labels("hr")).toEqual(["Separator"]);
		expect(labels("todo")).toEqual(["Task list"]);
	});

	it("matches nothing for an unknown query", () => {
		expect(labels("zzz")).toEqual([]);
	});
});
