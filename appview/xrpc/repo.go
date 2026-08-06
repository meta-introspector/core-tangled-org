package xrpc

import (
	"net/http"

	"tangled.org/core/appview/db"
	"tangled.org/core/appview/models"
	xrpcerr "tangled.org/core/xrpc/errors"
)

// resolveOwnedRepo loads the repo by its DID and checks the actor owns it.
func (x *Xrpc) resolveOwnedRepo(r *http.Request, repoDid string) (*models.Repo, *xrpcerr.XrpcError, int) {
	did, ok := actorDid(r)
	if !ok {
		e := xrpcerr.MissingActorDidError
		return nil, &e, http.StatusForbidden
	}

	repo, err := db.GetRepoByDid(x.DB, repoDid)
	if err != nil {
		e := notFoundError("repo not found")
		return nil, &e, http.StatusNotFound
	}

	if repo.Did != did {
		e := xrpcerr.AccessControlError(did)
		return nil, &e, http.StatusForbidden
	}

	return repo, nil, http.StatusOK
}
