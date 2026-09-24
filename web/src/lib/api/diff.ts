export interface DiffStat {
	insertions: number;
	deletions: number;
	files_changed: number;
}

export interface LineStat {
	insertions: number;
	deletions: number;
	files_changed?: number;
}
