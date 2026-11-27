package xrpc

import (
	"go/ast"
	"go/types"
	"strings"
	"testing"

	"golang.org/x/tools/go/packages"
)

const repoaccessPkg = "tangled.org/core/spindle/internal/repoaccess"

func TestXrpcCannotReachRawRepoOperations(t *testing.T) {
	pkgs, err := packages.Load(&packages.Config{
		Mode: packages.NeedName | packages.NeedTypes | packages.NeedTypesInfo | packages.NeedSyntax,
	}, ".")
	if err != nil || len(pkgs) != 1 {
		t.Fatalf("loading production xrpc package: %v (%d packages)", err, len(pkgs))
	}
	p := pkgs[0]
	if len(p.Errors) > 0 {
		t.Fatalf("checking production xrpc package: %v", p.Errors)
	}
	for ident, obj := range p.TypesInfo.Uses {
		if isRawXrpcPrivilege(obj) {
			t.Errorf("%s: xrpc must use repoaccess instead of %s.%s", p.Fset.Position(ident.Pos()), obj.Pkg().Path(), obj.Name())
		}
	}
}

func isRawXrpcPrivilege(obj types.Object) bool {
	if obj.Pkg() == nil {
		return false
	}
	path, name := obj.Pkg().Path(), obj.Name()
	const spindle = "tangled.org/core/spindle/"
	if strings.Contains(path, "/casbin/") {
		return true
	}
	switch path {
	case "database/sql":
		return name != "ErrNoRows"
	case "tangled.org/core/rbac", spindle + "artifactstore", spindle + "engine", spindle + "logview", "tangled.org/core/sqlite":
		return true
	case spindle + "db":
		switch name {
		case "BanEntry", "ErrInviteBanned", "ErrInviteNotFound", "ErrBannedSubject", "ErrNotBlocked", "ErrOwnerPaused", "SubjectDid", "CreatedAt":
			return false
		}
		return true
	case spindle + "secrets":
		switch name {
		case "ErrInvalidKeyIdent", "ErrKeyAlreadyPresent", "ErrKeyNotFound", "ValidateKey", "CreatedAt", "CreatedBy", "Key":
			return false
		}
		return true
	case spindle + "knotclient":
		switch name {
		case "Client", "ErrNoKnot", "Knot", "KnotOf", "KnotOfFresh", "Did", "Host", "Scheme":
			return false
		}
		return true
	case spindle + "webhook":
		switch name {
		case "ErrDeleted", "ErrDisabled", "ErrPaused", "ErrUnsubscribed":
			return false
		}
		return true
	case repoaccessPkg:
		return !transportAccess[name] || touchesRunGrant(obj)
	case "tangled.org/core/xrpc/serviceauth":
		return name == "Signer" || name == "NewSigner" || name == "Sign"
	}
	return false
}

// a run grant is admitted and spent by the worker, transport only hands over typed notices
func touchesRunGrant(obj types.Object) bool {
	isRun := func(t types.Type) bool {
		if p, ok := t.(*types.Pointer); ok {
			t = p.Elem()
		}
		n, ok := t.(*types.Named)
		return ok && n.Obj().Pkg() != nil && n.Obj().Pkg().Path() == repoaccessPkg && (n.Obj().Name() == "RunGrant" || n.Obj().Name() == "QueueClaim")
	}
	switch o := obj.(type) {
	case *types.TypeName:
		return isRun(o.Type())
	case *types.Func:
		sig := o.Type().(*types.Signature)
		if sig.Recv() != nil && isRun(sig.Recv().Type()) {
			return true
		}
		for i := range sig.Results().Len() {
			if isRun(sig.Results().At(i).Type()) {
				return true
			}
		}
	}
	return false
}

// what transport may name in repoaccess: principals, the grant constructors that take one, and
// operations on a grant. service entry points that take a bare did stay with the worker
var transportAccess = map[string]bool{
	"Access":                    true,
	"Active":                    true,
	"AddSecret":                 true,
	"Approve":                   true,
	"Cancel":                    true,
	"CreateWebhook":             true,
	"Declare":                   true,
	"Definitions":               true,
	"DeleteWebhook":             true,
	"ErrAuthorityUnavailable":   true,
	"ErrDeclarationUnavailable": true,
	"ErrDeliveryNotFound":       true,
	"ErrOtherSpindle":           true,
	"ErrPublicDenied":           true,
	"ErrRefused":                true,
	"ErrWebhookNotFound":        true,
	"Events":                    true,
	"FollowLogs":                true,
	"KnotNotice":                true,
	"ListWebhooks":              true,
	"LogGrant":                  true,
	"Pipeline":                  true,
	"PrepareLogs":               true,
	"Principal":                 true,
	"Push":                      true,
	"PushGrant":                 true,
	"QueryPipelines":            true,
	"Read":                      true,
	"ReadGrant":                 true,
	"RemoveSecret":              true,
	"Retry":                     true,
	"RetryDelivery":             true,
	"Secret":                    true,
	"Secrets":                   true,
	"Settings":                  true,
	"SettingsGrant":             true,
	"Trigger":                   true,
	"URL":                       true,
	"UpdateWebhook":             true,
	"VerifiedPrincipal":         true,
	"Watch":                     true,
	"WebhookDeliveries":         true,
	"WebhookUpdate":             true,
}

// unlocking secrets and signing as the spindle for a repo belong in repoaccess. these read as the
// spindle without a grant, listed so a new path gets reviewed
var credentialCallers = map[string]string{
	"tangled.org/core/spindle.Spindle.applyCollaboratorMark":     "rereads a collaborator record the firehose marked",
	"tangled.org/core/spindle.Spindle.applyPatch":                "reads the patch record of a pull on a served repo",
	"tangled.org/core/spindle.Spindle.defaultBranch":             "reads the default branch for a schedule or manual trigger",
	"tangled.org/core/spindle.Spindle.ensureRepoWithDeclaration": "reads the manifest and status of a repo a verified notice named",
	"tangled.org/core/spindle.Spindle.fetchCollaborators":        "lists the roster to rebuild the collaborator projection",
	"tangled.org/core/spindle.Spindle.handlePush":                "diffs a push the hosting knot signed",
	"tangled.org/core/spindle.Spindle.loadRepoSchedules":         "reads workflow files of a repo with a schedule claim",
	"tangled.org/core/spindle.Spindle.readWorkflowDirForRepo":    "reads workflow files for an admitted run",
	"tangled.org/core/spindle.Spindle.syncPullTicket":            "follows a pull ticket for the pull trigger",
	"tangled.org/core/spindle.Spindle.walkPullTicket":            "follows a pull ticket for the pull trigger",
	"tangled.org/core/spindle.Spindle.syncRepo":                  "fetches the checkout for an admitted run",
	"tangled.org/core/spindle.Spindle.triggerManual":             "checks the ref of a manual trigger after its push grant",
	"tangled.org/core/spindle.copyRepoSecrets":                   "rekeys legacy secrets offline, inside the vault",
}

const (
	knotclientPkg = "tangled.org/core/spindle/knotclient"
	secretsPkg    = "tangled.org/core/spindle/secrets"
	signerPkg     = "tangled.org/core/xrpc/serviceauth"
)

func TestOnlyRepoaccessMintsRepoCredentials(t *testing.T) {
	pkgs, err := packages.Load(&packages.Config{
		Mode: packages.NeedName | packages.NeedTypes | packages.NeedTypesInfo | packages.NeedSyntax,
	}, "tangled.org/core/spindle/...")
	if err != nil {
		t.Fatalf("loading spindle: %v", err)
	}
	sinks := credentialSinks(t, pkgs)
	used := map[string]bool{}
	for _, p := range pkgs {
		if len(p.Errors) > 0 {
			t.Fatalf("checking %s: %v", p.PkgPath, p.Errors)
		}
		switch p.PkgPath {
		case repoaccessPkg, knotclientPkg, secretsPkg:
			continue
		}
		for _, file := range p.Syntax {
			for _, decl := range file.Decls {
				caller := p.PkgPath + "." + declName(decl)
				ast.Inspect(decl, func(n ast.Node) bool {
					ident, ok := n.(*ast.Ident)
					if !ok || !sinks.reaches(p.TypesInfo.Uses[ident]) {
						return true
					}
					if _, ok := credentialCallers[caller]; ok {
						used[caller] = true
						return true
					}
					t.Errorf("%s: %s reaches %s outside repoaccess", p.Fset.Position(ident.Pos()), caller, ident.Name)
					return true
				})
			}
		}
	}
	for caller := range credentialCallers {
		if !used[caller] {
			t.Errorf("%s no longer mints repo credentials, drop it from the list", caller)
		}
	}
}

type sinkSet struct {
	funcs map[*types.Func]bool
	// what an interface method could dispatch to
	holders []types.Type
}

// knotclient methods sign with the spindle's key for every knot read, so a method counts when
// anything it calls in the package does
func credentialSinks(t *testing.T, pkgs []*packages.Package) sinkSet {
	t.Helper()
	sinks := sinkSet{funcs: map[*types.Func]bool{}}
	calls := map[*types.Func][]*types.Func{}
	for _, p := range pkgs {
		if p.PkgPath != knotclientPkg && p.PkgPath != secretsPkg {
			continue
		}
		for name, holder := range map[string]string{"Client": knotclientPkg, "Manager": secretsPkg} {
			if p.PkgPath == holder {
				typ := p.Types.Scope().Lookup(name).Type()
				if _, ok := typ.Underlying().(*types.Interface); !ok {
					typ = types.NewPointer(typ)
				}
				sinks.holders = append(sinks.holders, typ)
			}
		}
		for _, file := range p.Syntax {
			for _, decl := range file.Decls {
				fn, ok := decl.(*ast.FuncDecl)
				if !ok {
					continue
				}
				self := p.TypesInfo.Defs[fn.Name].(*types.Func)
				ast.Inspect(fn, func(n ast.Node) bool {
					if ident, ok := n.(*ast.Ident); ok {
						if callee, ok := p.TypesInfo.Uses[ident].(*types.Func); ok {
							calls[self] = append(calls[self], callee.Origin())
						}
					}
					return true
				})
			}
		}
		for _, obj := range p.TypesInfo.Defs {
			if fn, ok := obj.(*types.Func); ok && p.PkgPath == secretsPkg && fn.Name() == "GetSecretsUnlocked" {
				sinks.funcs[fn] = true
			}
		}
	}
	for changed := true; changed; {
		changed = false
		for caller, callees := range calls {
			if sinks.funcs[caller] {
				continue
			}
			for _, callee := range callees {
				if sinks.funcs[callee] || callee.Pkg() != nil && callee.Pkg().Path() == signerPkg && callee.Name() == "Sign" {
					sinks.funcs[caller], changed = true, true
					break
				}
			}
		}
	}
	return sinks
}

func (s sinkSet) reaches(obj types.Object) bool {
	fn, ok := obj.(*types.Func)
	if !ok || fn.Pkg() == nil {
		return false
	}
	fn = fn.Origin()
	if s.funcs[fn] || fn.Pkg().Path() == signerPkg && fn.Name() == "Sign" {
		return true
	}
	recv := fn.Type().(*types.Signature).Recv()
	if recv == nil {
		return false
	}
	iface, ok := recv.Type().Underlying().(*types.Interface)
	if !ok {
		return false
	}
	for _, holder := range s.holders {
		if !types.Implements(holder, iface) {
			continue
		}
		method, _, _ := types.LookupFieldOrMethod(holder, true, nil, fn.Name())
		if m, ok := method.(*types.Func); ok && s.funcs[m.Origin()] {
			return true
		}
	}
	return false
}

func declName(decl ast.Decl) string {
	switch d := decl.(type) {
	case *ast.FuncDecl:
		return funcName(d)
	case *ast.GenDecl:
		var names []string
		for _, spec := range d.Specs {
			if v, ok := spec.(*ast.ValueSpec); ok {
				for _, n := range v.Names {
					names = append(names, n.Name)
				}
			}
		}
		return strings.Join(names, ",")
	}
	return ""
}

func funcName(fn *ast.FuncDecl) string {
	if fn.Recv == nil || len(fn.Recv.List) == 0 {
		return fn.Name.Name
	}
	recv := fn.Recv.List[0].Type
	if star, ok := recv.(*ast.StarExpr); ok {
		recv = star.X
	}
	if index, ok := recv.(*ast.IndexExpr); ok {
		recv = index.X
	}
	if ident, ok := recv.(*ast.Ident); ok {
		return ident.Name + "." + fn.Name.Name
	}
	return fn.Name.Name
}
