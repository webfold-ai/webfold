// JSONL adapter for Firecrawl's pinned Go HTML-to-Markdown converter.
// The copied converter.go is byte-identical to
// firecrawl/firecrawl@51bdd34f1ae5983dde2fedb66a867e048d0886d5.
package main

import (
	"bufio"
	"encoding/json"
	"fmt"
	"os"
	"time"
)

type input struct {
	ID      string `json:"id"`
	Path    string `json:"path"`
	Repeats int    `json:"repeats"`
}

func main() {
	converter := NewConverter()
	scanner := bufio.NewScanner(os.Stdin)
	scanner.Buffer(make([]byte, 64*1024), 16*1024*1024)
	for scanner.Scan() {
		var row input
		if err := json.Unmarshal(scanner.Bytes(), &row); err != nil {
			panic(err)
		}
		html, err := os.ReadFile(row.Path)
		if err != nil {
			panic(err)
		}
		if row.Repeats < 1 {
			row.Repeats = 1
		}
		if _, err := converter.ConvertHTMLToMarkdown(string(html)); err != nil {
			panic(err)
		}
		times := make([]int64, 0, row.Repeats)
		markdown := ""
		for i := 0; i < row.Repeats; i++ {
			started := time.Now()
			markdown, err = converter.ConvertHTMLToMarkdown(string(html))
			times = append(times, time.Since(started).Nanoseconds())
			if err != nil {
				panic(err)
			}
		}
		encoded, err := json.Marshal(map[string]any{
			"id": row.ID, "ns": times, "markdown": markdown,
		})
		if err != nil {
			panic(err)
		}
		fmt.Println(string(encoded))
	}
	if err := scanner.Err(); err != nil {
		panic(err)
	}
}
