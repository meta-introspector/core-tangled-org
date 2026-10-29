// Package emailtemplate is the branded HTML shell shared by every deliberi email.
package emailtemplate

import "strings"

// Shell wraps title and bodyHTML in the Tangled-branded email document.
func Shell(title, bodyHTML, assetsURL string) string {
	assets := strings.TrimSuffix(assetsURL, "/")
	return `<!DOCTYPE html>
<html dir="ltr" lang="en">
<head>
<meta charset="UTF-8">
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<title>` + title + `</title>
<style>
@font-face{font-family:'TimelessSans';src:url('` + assets + `/fonts/TimelessSansVF.woff2') format('woff2');font-weight:300 800;font-style:normal;}
</style>
</head>
<body style="background-color:#ffffff;margin:0;padding:0;font-family:'TimelessSans',ui-sans-serif,system-ui,-apple-system,BlinkMacSystemFont,'Segoe UI',Arial,sans-serif;-webkit-font-smoothing:antialiased;">
<table border="0" width="100%" cellpadding="0" cellspacing="0" role="presentation" align="center">
  <tbody>
    <tr>
      <td style="background-color:#ffffff;padding:16px;color:#0a0a0a;font-size:15px;line-height:24px;font-weight:400;overflow-wrap:anywhere;">
        <table align="center" border="0" cellpadding="0" cellspacing="0" role="presentation" style="max-width:600px;width:100%;table-layout:fixed;color:#0a0a0a;background-color:#ffffff;margin-left:auto;margin-right:auto;">
          <tbody>
            <tr>
              <td>
                <div style="padding-bottom:16px;">
                  <img src="` + assets + `/dolly.png" width="40" height="40" alt="Tangled" style="display:block;border:0;">
                </div>
` + bodyHTML + `
                <div style="border-top:1px solid #e5e5e5;margin-top:32px;padding-top:16px;">
                  <p style="font-size:12px;line-height:16px;margin:0;color:#737373;">Tangled Labs Oy. &copy; 2026 &middot; <a href="https://tangled.org" style="color:#737373;text-decoration:underline;">tangled.org</a></p>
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
