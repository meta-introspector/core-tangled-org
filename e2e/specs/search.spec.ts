import {
	bobbin,
	type Ctx,
	exactLink,
	flow,
	git,
	hydrant,
	knotCopy,
	link,
	manifestId,
	not,
	refsId,
	target,
	text,
	through,
	where
} from "../harness/flow";
import { stamp, until } from "../harness/net";

const reposOf = (query: string) =>
	where(
		`the actor's repos tab${query && ` searched for ${query}`}`,
		(ctx) => `/${ctx.actor.handle}?tab=repos${query && `&q=${encodeURIComponent(query)}`}`
	);

let firstRepo = "";

const searchBox = target("the repo search", (tab) => tab.getByLabel("Search repositories"));
const searchedFor = (name: (ctx: Ctx) => string) =>
	where("the repos tab searched for the new repo", (ctx) => reposOf(name(ctx)).path(ctx));

const twoRepos = (name: string) =>
	flow(name)
		.actor("owner")
		.repo()
		.step("remember the first repo", async (ctx) => {
			firstRepo = ctx.repo.name;
		})
		.repo()
		.follow(manifestId, through(knotCopy, hydrant, bobbin));

twoRepos("a profile's repo search finds a repo made today")
	.open(searchedFor((ctx) => ctx.repo.name))
	.sees(exactLink((ctx) => ctx.repo.name))
	.sees(not(exactLink(() => firstRepo)))
	.open(reposOf("no-such-repo"))
	.sees(text('No repositories match "no-such-repo".'));

twoRepos("typing in the profile's repo search narrows the list")
	.open(reposOf(""))
	.sees(exactLink((ctx) => ctx.repo.name))
	.sees(exactLink(() => firstRepo))
	.fill(searchBox, (ctx) => ctx.repo.name)
	.press("Enter")
	.at(searchedFor((ctx) => ctx.repo.name))
	.sees(exactLink((ctx) => ctx.repo.name))
	.sees(not(exactLink(() => firstRepo)));

twoRepos("clearing the profile's repo search brings the whole list back")
	.open(searchedFor((ctx) => ctx.repo.name))
	.sees(not(exactLink(() => firstRepo)))
	.click(link("Clear search"))
	.at(reposOf(""))
	.sees(exactLink((ctx) => ctx.repo.name))
	.sees(exactLink(() => firstRepo));

const topbarSearch = target("the top bar search", (tab) =>
	tab.getByRole("searchbox", { name: "Search", exact: true })
);
const repoResult = target("the repo in the results", (tab, ctx) =>
	tab.getByRole("link", { name: ctx.repo.path.slice(1), exact: true })
);

flow("searching the top bar for a repo by name finds the repo")
	.actor("owner")
	.repo()

	.open(where("the home page", () => "/"))
	.fill(topbarSearch, (ctx) => ctx.repo.name)
	.press("Enter")
	.at(where("the search page", (ctx) => `/search?q=${ctx.repo.name}`))
	.sees(repoResult);

// one word per worker, so only this flow's repo can match it
const word = `zq${stamp()}`;
const codeSearch = where(
	"the code search",
	() => `/search?type=code&q=${encodeURIComponent(word)}`
);

// the index builds after a push, so ask again until it knows the word
const searchUntilFound = async (ctx: Ctx) => {
	await until(`code search should find ${word}`, 60_000, async () => {
		await ctx.page.goto(codeSearch.path(ctx), { waitUntil: "networkidle" });
		const found = await repoResult.locate(ctx.page, ctx).isVisible({ timeout: 3000 });
		return [found, (await ctx.page.getByRole("main").innerText()).slice(0, 200)];
	});
};

flow("code search finds a word that was pushed to a repo")
	.actor("owner")
	.repo()
	.push({ "needle.txt": `${word}\n` })
	.follow(refsId, through(git, knotCopy, hydrant, bobbin))
	.open(where("the home page", () => "/"))
	.step("search for it until the index has it", searchUntilFound)
	.sees(repoResult);
