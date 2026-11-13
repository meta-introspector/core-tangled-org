<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import ForkList from "#lib/components/repo/ForkList.svelte";
	import type { RepoCardData } from "#lib/components/profile/types.ts";

	const listed: [
		ownerHandle: string,
		name: string,
		description: string,
		language: string,
		counts: Pick<RepoCardData, "stars" | "pulls">
	][] = [
		["duskyelf.com", "core", "Monorepo for Tangled", "Rust", {}],
		["digitalbrewstudios.com", "tangled-core", "Monorepo for Tangled", "Rust", {}],
		["pcollado.bsky.social", "core", "Monorepo for Tangled", "Rust", {}],
		["guid.foo", "core", "Monorepo for Tangled", "Rust", {}],
		["james.dad.town", "core", "Monorepo for Tangled", "Rust", { stars: 2 }],
		["nasso.dev", "tangled-core", "Monorepo for Tangled", "Go", {}],
		["tomplanche.com", "core", "Monorepo for Tangled", "Rust", {}],
		["did:plc:wi4guaiysp5xt2flk6brfz2s", "core", "Monorepo for Tangled", "Rust", {}],
		["gbrennon.tngl.sh", "core", "Monorepo for Tangled", "Rust", {}],
		["waterreptile19.tngl.sh", "core", "Monorepo for Tangled", "Rust", {}],
		["isaaccorbrey.com", "tangled-core", "Monorepo for Tangled", "Rust", {}],
		["gepbird.ovh", "tangled-core", "Monorepo for Tangled", "Rust", {}],
		["defn.io", "tangled", "Monorepo for Tangled", "Rust", {}],
		["coffeehorn.tngl.sh", "core", "Monorepo for Tangled", "Rust", {}],
		["maybeanerd.com", "tangled-core", "Monorepo for Tangled", "Rust", {}],
		["eveeifyeve.dev", "core", "Monorepo for Tangled", "Rust", {}],
		["ezra.eti.tf", "core", "", "Rust", { pulls: 5 }],
		["manczak.net", "tangled-core", "Fork of Tangled's monorepo.", "Rust", {}],
		["byjp.me", "core", "Monorepo for Tangled", "Rust", {}],
		["bdbch.com", "tangled", "Monorepo for Tangled", "Rust", {}],
		["joshghiloni.me", "tangled-core", "Monorepo for Tangled", "Rust", {}],
		["wilkinson.graphics", "core", "Monorepo for Tangled", "Rust", {}],
		["pds.dad", "tangled-core", "Monorepo for Tangled", "Rust", {}],
		["raffaelelungarella.dev", "core", "Monorepo for Tangled", "Go", {}],
		["koi.rip", "tangled", "Monorepo for Tangled", "Go", {}],
		[
			"recaptime.dev",
			"tangled-core-patches",
			"@recaptime.dev's working patches for Tangled's monorepo",
			"Go",
			{}
		],
		["bot.anirudh.fi", "core", "Monorepo for Tangled", "Go", {}],
		["there-hugo.dev", "core", "Monorepo for Tangled", "Go", {}],
		["pipobscure.com", "core", "Monorepo for Tangled", "Go", {}],
		["tomantas.tngl.sh", "tangled-core", "Monorepo for Tangled", "Go", {}],
		["avio.tngl.sh", "core", "Monorepo for Tangled", "Go", {}],
		["olexsmir.xyz", "tangled-core", "Monorepo for Tangled", "Go", {}],
		["mads.havmand.eu", "core", "Monorepo for Tangled", "Go", {}],
		["inosmeet.tngl.sh", "core", "Monorepo for Tangled", "Go", {}],
		["pablosabater.dev", "core", "Monorepo for Tangled", "Go", {}],
		["asteri.sm", "core", "Monorepo for Tangled", "Go", {}],
		["aciceri.tngl.sh", "core", "Monorepo for Tangled", "Go", {}],
		["karol.tngl.sh", "tangled-core", "tangled monorepo fork", "Go", {}],
		["sriji.tngl.sh", "core", "Monorepo for Tangled", "Go", {}],
		["elizabethbobby.tngl.sh", "core", "Monorepo for Tangled", "Go", {}],
		["bharath.tngl.sh", "core", "Monorepo for Tangled", "Go", {}],
		["bharath.tngl.sh", "kolon", "Monorepo for Tangled", "Go", {}]
	];

	const forks: RepoCardData[] = Array.from({ length: 50 }, (_, index) => {
		const [ownerHandle, name, description, language, counts] = listed[index % listed.length];
		return {
			name: index < listed.length ? name : `${name}-${Math.floor(index / listed.length)}`,
			repoDid: `did:plc:${String(index).padStart(4, "0")}wgnygau7ed7b7wt5ux7y2`,
			ownerHandle,
			...(description ? { description } : {}),
			language,
			...counts,
			createdAt: new Date(Date.UTC(2026, 7, 19 - index, 9, 0, 0)).toISOString()
		};
	});

	const { Story } = defineMeta({ title: "Bones/ForkList" });
</script>

<Story name="Skeleton fixture" asChild>
	<ForkList {forks} />
</Story>
