export interface BlameAuthor {
	// git's author name, the only field guaranteed to exist
	name: string;
	did?: string;
	handle?: string;
}

export interface BlameCommit {
	sha: string;
	subject: string;
	when: string;
	author: BlameAuthor;
}

// one entry per run of consecutive lines sharing a commit, sorted by start
export interface BlameRun {
	start: number;
	count: number;
	commit: BlameCommit;
}

export type Blame = BlameRun[];

export const commitForLine = (blame: Blame, line: number): BlameCommit | undefined => {
	let low = 0;
	let high = blame.length - 1;
	while (low <= high) {
		const mid = (low + high) >> 1;
		const run = blame[mid];
		if (line < run.start) high = mid - 1;
		else if (line >= run.start + run.count) low = mid + 1;
		else return run.commit;
	}
	return undefined;
};
