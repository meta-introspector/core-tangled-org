package xrpc

import (
	"fmt"
	"log/slog"
	"net/http"
	"runtime"

	"github.com/bluekeyes/go-gitdiff/gitdiff"
	"github.com/dustin/go-humanize"
	"tangled.org/core/knotserver/git"
	"tangled.org/core/types"
	xrpcerr "tangled.org/core/xrpc/errors"
)

func (x *Xrpc) RepoCompare(w http.ResponseWriter, r *http.Request) {
	var memBefore runtime.MemStats
	runtime.ReadMemStats(&memBefore)
	defer func() {
		var memAfter runtime.MemStats
		runtime.ReadMemStats(&memAfter)

		x.Logger.Info("repo.compare memory",
			slog.Group("request",
				slog.String("repo", r.URL.Query().Get("repo")),
				slog.String("rev1", r.URL.Query().Get("rev1")),
				slog.String("rev2", r.URL.Query().Get("rev2")),
			),
			slog.Group("mem_before",
				slog.String("heap_alloc", humanize.IBytes(memBefore.HeapAlloc)),
				slog.String("heap_inuse", humanize.IBytes(memBefore.HeapInuse)),
				slog.String("total_alloc", humanize.IBytes(memBefore.TotalAlloc)),
				slog.String("sys", humanize.IBytes(memBefore.Sys)),
			),
			slog.Group("mem_after",
				slog.String("heap_alloc", humanize.IBytes(memAfter.HeapAlloc)),
				slog.String("heap_inuse", humanize.IBytes(memAfter.HeapInuse)),
				slog.String("total_alloc", humanize.IBytes(memAfter.TotalAlloc)),
				slog.String("sys", humanize.IBytes(memAfter.Sys)),
			),
			slog.Group("mem_delta",
				slog.String("total_alloc", humanize.IBytes(memAfter.TotalAlloc-memBefore.TotalAlloc)),
				slog.Uint64("mallocs", memAfter.Mallocs-memBefore.Mallocs),
				slog.Uint64("num_gc", uint64(memAfter.NumGC-memBefore.NumGC)),
			),
		)
	}()

	repo := r.URL.Query().Get("repo")
	repoPath, err := x.parseRepoParam(repo)
	if err != nil {
		writeError(w, err.(xrpcerr.XrpcError), http.StatusBadRequest)
		return
	}

	rev1 := r.URL.Query().Get("rev1")
	if rev1 == "" {
		writeError(w, xrpcerr.NewXrpcError(
			xrpcerr.WithTag("InvalidRequest"),
			xrpcerr.WithMessage("missing rev1 parameter"),
		), http.StatusBadRequest)
		return
	}

	rev2 := r.URL.Query().Get("rev2")
	if rev2 == "" {
		writeError(w, xrpcerr.NewXrpcError(
			xrpcerr.WithTag("InvalidRequest"),
			xrpcerr.WithMessage("missing rev2 parameter"),
		), http.StatusBadRequest)
		return
	}

	gr, err := git.PlainOpen(repoPath)
	if err != nil {
		writeError(w, xrpcerr.RepoNotFoundError, http.StatusNoContent)
		return
	}

	commit1, err := gr.ResolveRevision(rev1)
	if err != nil {
		x.Logger.Error("error resolving revision 1", "msg", err.Error())
		writeError(w, xrpcerr.NewXrpcError(
			xrpcerr.WithTag("RevisionNotFound"),
			xrpcerr.WithMessage(fmt.Sprintf("error resolving revision %s", rev1)),
		), http.StatusBadRequest)
		return
	}

	commit2, err := gr.ResolveRevision(rev2)
	if err != nil {
		x.Logger.Error("error resolving revision 2", "msg", err.Error())
		writeError(w, xrpcerr.NewXrpcError(
			xrpcerr.WithTag("RevisionNotFound"),
			xrpcerr.WithMessage(fmt.Sprintf("error resolving revision %s", rev2)),
		), http.StatusBadRequest)
		return
	}

	rawPatch, formatPatch, err := gr.FormatPatch(commit1, commit2)
	if err != nil {
		x.Logger.Error("error comparing revisions", "msg", err.Error())
		writeError(w, xrpcerr.NewXrpcError(
			xrpcerr.WithTag("CompareError"),
			xrpcerr.WithMessage("error comparing revisions"),
		), http.StatusBadRequest)
		return
	}

	var combinedPatch []*gitdiff.File
	var combinedPatchRaw string
	// we need the combined patch
	if len(formatPatch) >= 2 {
		mergeBaseCommit, err := gr.MergeBase(commit1, commit2)
		if err != nil {
			x.Logger.Error("error comparing revisions", "msg", err.Error())
		} else {
			diffTree, err := gr.DiffTree(mergeBaseCommit, commit2)
			if err != nil {
				x.Logger.Error("error comparing revisions", "msg", err.Error())
			} else {
				combinedPatch = diffTree.Diff
				combinedPatchRaw = diffTree.Patch
			}
		}
	}

	response := types.RepoFormatPatchResponse{
		Rev1:             commit1.Hash.String(),
		Rev2:             commit2.Hash.String(),
		FormatPatch:      formatPatch,
		FormatPatchRaw:   rawPatch,
		CombinedPatch:    combinedPatch,
		CombinedPatchRaw: combinedPatchRaw,
	}

	x.writeJson(w, response)
}
