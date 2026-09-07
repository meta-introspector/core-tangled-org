package emit

import (
	"strconv"
	"strings"
)

func Esc(v string) string {
	return "'" + strings.ReplaceAll(v, "'", "''") + "'"
}

type Cell struct {
	V   string
	Nil bool
	Num bool
	Int int64
}

func Insert(b *strings.Builder, head string, rows [][]Cell) {
	for _, row := range rows {
		b.WriteString(head)
		b.WriteString("(")
		for j, cell := range row {
			if j > 0 {
				b.WriteString(", ")
			}
			if cell.Nil {
				b.WriteString("NULL")
			} else if cell.Num {
				b.WriteString(strconv.FormatInt(cell.Int, 10))
			} else {
				b.WriteString(Esc(cell.V))
			}
		}
		b.WriteString(");\n")
	}
	b.WriteString("\n")
}
