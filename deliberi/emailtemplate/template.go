// Package emailtemplate is the branded HTML shell shared by every deliberi email.
package emailtemplate

import "strings"

// Shell wraps title and bodyHTML in the Tangled-branded email document.
func Shell(title, bodyHTML, assetsURL string) string {
	return `<!DOCTYPE html>
<html dir="ltr" lang="en">
<head>
<meta charset="UTF-8">
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<title>` + title + `</title>
</head>
<body style="background-color:#ffffff;padding:0;font-family:'Inter',-apple-system,BlinkMacSystemFont,'Segoe UI',sans-serif;">
<table border="0" width="100%" cellpadding="0" cellspacing="0" role="presentation" align="center">
  <tbody>
    <tr>
      <td style="background-color:#ffffff;padding:16px;color:#111827;font-size:16px;font-weight:400;">
        <table align="center" border="0" cellpadding="0" cellspacing="0" role="presentation" style="max-width:600px;width:100%;table-layout:fixed;color:#111827;background-color:#ffffff;margin-left:auto;margin-right:auto;">
          <tbody>
            <tr>
              <td>
                <div style="padding-bottom:16px;">
                  <img src="` + strings.TrimSuffix(assetsURL, "/") + `/dolly.png" width="40" height="40" alt="Tangled" style="display:block;border:0;">
                </div>
` + bodyHTML + `
                <div style="border-top:1px solid #e5e7eb;margin-top:32px;padding-top:16px;">
                  <p style="font-size:14px;line-height:20px;margin:0;color:#6b7280;">Tangled Labs Oy. &copy; 2026 &middot; <a href="https://tangled.org" style="color:#6b7280;text-decoration:underline;">tangled.org</a></p>
                </div>
              </td>
            </tr>
          </tbody>
        </table>
      </td>
    </tr>
  </tbody>
</table>
</body>
</html>`
}
