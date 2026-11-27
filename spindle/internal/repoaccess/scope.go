package repoaccess

func sameAuthority(a, b scope) bool {
	return a.access == b.access && a.repo.RepoDid == b.repo.RepoDid && a.repo.Owner == b.repo.Owner && a.repo.Knot == b.repo.Knot && a.private == b.private
}
