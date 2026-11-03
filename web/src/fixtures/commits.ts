import type { CommitSummary } from "#lib/components/repo/types.ts";

export const commit: CommitSummary = {
	hash: "0123456789abcdef0123456789abcdef01234567",
	shortHash: "01234567",
	subject: "add a storybook fixture",
	body: "this body is hidden until the disclosure button is pressed.",
	authorName: "alice",
	authorEmail: "alice@tangled.org",
	when: "2026-07-28T09:00:00Z"
};

export const worstCaseSignOffBody = [
	"Signed-off-by: Aleksandra Wiśniewska-Kowalczyk <aleksandra.wisniewska-kowalczyk@northwind-industries-holdings.example.com>",
	"Signed-off-by: Jo <jo@jo.dev>",
	"signed-off-by:  Jo <JO@jo.dev>",
	"Signed-off-by: Nguyễn Thị Minh Khai <khai@tangled.org>",
	"Signed-off-by: محمد عبد الرحمن <m.abdelrahman@example.org>",
	"Signed-off-by: 王小明 <xiaoming.wang@example.cn>",
	"Signed-off-by: dependabot[bot] <49699333+dependabot[bot]@users.noreply.github.com>",
	"Signed-off-by:  <noname@example.com>",
	"Signed-off-by: Bartholomew Fitzgerald-Montgomery III <bartholomew.fitzgerald@northwind-industries-holdings.example.com>"
].join("\n");

export const worstCaseCommitter = {
	committerDid: "did:plc:ewvi7nxzyoun6zhxrhs64oiz",
	committerHandle: "aleksandra-wisniewska-kowalczyk.northwind-industries-holdings.example.com"
};
