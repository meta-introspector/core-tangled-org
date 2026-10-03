import { defineLexiconConfig } from "@atcute/lex-cli";

// generate tangled types; resolve com.atproto refs from @atcute/atproto.
export default defineLexiconConfig({
	formatter: { type: "prettier" },
	generate: {
		outdir: "src/lib/api/lexicons/",
		clean: true,
		imports: ["@atcute/atproto"],
		files: [
			"../lexicons/*.json",
			"../lexicons/com/bad-example/pocket/*.json",
			"../lexicons/bobbin/**/*.json",
			"../lexicons/actor/**/*.json",
			"../lexicons/ci/**/*.json",
			"../lexicons/embed/**/*.json",
			"../lexicons/feed/**/*.json",
			"../lexicons/git/**/*.json",
			"../lexicons/graph/**/*.json",
			"../lexicons/identity/**/*.json",
			"../lexicons/issue/**/*.json",
			"../lexicons/knot/**/*.json",
			"../lexicons/label/**/*.json",
			"../lexicons/markup/**/*.json",
			"../lexicons/org/tangled/repo/{manifest,declaration,defs}.json",
			"../lexicons/org/tangled/track/{ticket,defs,getTicketView}.json",
			"../lexicons/org/tangled/review/patch.json",
			"../lexicons/org/tangled/git/oid.json",
			"../lexicons/org/tangled/markup/**/*.json",
			"../lexicons/org/tangled/label/defs.json",
			"../lexicons/org/tangled/snippet/string.json",
			"../lexicons/org/tangled/temp/actor/*.json",
			"../lexicons/org/tangled/temp/git/*.json",
			"../lexicons/org/tangled/temp/server/*.json",
			"../lexicons/pipeline/**/*.json",
			"../lexicons/publicKey/**/*.json",
			"../lexicons/pulls/**/*.json",
			"../lexicons/query/**/*.json",
			"../lexicons/repo/**/*.json",
			"../lexicons/search/**/*.json",
			"../lexicons/spindle/**/*.json",
			"../lexicons/string/**/*.json",
			"../lexicons/temp/**/*.json",
			"../lexicons/sync/**/*.json"
		]
	}
});
