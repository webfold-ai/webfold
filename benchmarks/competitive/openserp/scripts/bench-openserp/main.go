// Standalone benchmark driver for karust/openserp parser units.
// Replicates what `go test ./baidu/...` does internally but with explicit
// per-fixture wall-clock measurement of the ParseHTML function so we can
// compare to webfold's webfold::serp::normalize on the same fixture bytes.
//
// Build with:  go build -o bench-openserp .
// Run with:    ./bench-openserp <openserp-upstream-root> <output.jsonl>
package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"time"

	baidu "github.com/karust/openserp/baidu"
	bing "github.com/karust/openserp/bing"
	ddg "github.com/karust/openserp/duckduckgo"
	ecosia "github.com/karust/openserp/ecosia"
	google "github.com/karust/openserp/google"
	yandex "github.com/karust/openserp/yandex"
)

// ParseFunc mirrors the openserp ParseHTML signatures.
type ParseFunc func(io.Reader) (int, error)

func parseBaidu(html []byte) ParseFunc {
	return func(r io.Reader) (int, error) {
		res, err := baidu.ParseHTML(r)
		return len(res), err
	}
}
func parseBing(html []byte) ParseFunc {
	return func(r io.Reader) (int, error) {
		res, err := bing.ParseHTML(r)
		return len(res), err
	}
}
func parseDDG(html []byte) ParseFunc {
	return func(r io.Reader) (int, error) {
		res, err := ddg.ParseHTML(r)
		return len(res), err
	}
}
func parseEcosia(html []byte) ParseFunc {
	return func(r io.Reader) (int, error) {
		res, err := ecosia.ParseHTML(r)
		return len(res), err
	}
}
func parseGoogle(html []byte) ParseFunc {
	return func(r io.Reader) (int, error) {
		res, err := google.ParseHTML(r)
		return len(res), err
	}
}
func parseYandex(html []byte) ParseFunc {
	return func(r io.Reader) (int, error) {
		res, err := yandex.ParseHTML(r)
		return len(res), err
	}
}

func main() {
	if len(os.Args) < 3 {
		fmt.Fprintln(os.Stderr, "usage: bench-openserp <openserp-upstream-root> <output.jsonl>")
		os.Exit(2)
	}
	root := os.Args[1]
	out := os.Args[2]
	f, err := os.Create(out)
	if err != nil {
		panic(err)
	}
	defer f.Close()
	enc := json.NewEncoder(f)

	type engineSpec struct {
		name string
		make ParseFunc
	}
	engines := []engineSpec{
		{"baidu", nil},
		{"bing", nil},
		{"duckduckgo", nil},
		{"ecosia", nil},
		{"google", nil},
		{"yandex", nil},
	}

	for _, eng := range engines {
		testdir := filepath.Join(root, eng.name, "testdata")
		entries, err := os.ReadDir(testdir)
		if err != nil {
			fmt.Fprintf(os.Stderr, "skip %s: %v\n", eng.name, err)
			continue
		}
		for _, entry := range entries {
			if entry.IsDir() || filepath.Ext(entry.Name()) != ".html" {
				continue
			}
			path := filepath.Join(testdir, entry.Name())
			html, err := os.ReadFile(path)
			if err != nil {
				fmt.Fprintf(os.Stderr, "skip %s: %v\n", path, err)
				continue
			}
			var parser ParseFunc
			switch eng.name {
			case "baidu":
				parser = parseBaidu(html)
			case "bing":
				parser = parseBing(html)
			case "duckduckgo":
				parser = parseDDG(html)
			case "ecosia":
				parser = parseEcosia(html)
			case "google":
				parser = parseGoogle(html)
			case "yandex":
				parser = parseYandex(html)
			}
			// Three repeats; min is the hot path.
			var timesNs []int64
			var lastN int
			var lastErr error
			for i := 0; i < 3; i++ {
				start := time.Now()
				lastN, lastErr = parser(bytes.NewReader(html))
				timesNs = append(timesNs, time.Since(start).Nanoseconds())
			}
			minNs := timesNs[0]
			for _, t := range timesNs {
				if t < minNs {
					minNs = t
				}
			}
			errStr := ""
			if lastErr != nil {
				errStr = lastErr.Error()
			}
			row := map[string]any{
				"engine":       eng.name,
				"fixture":      entry.Name(),
				"bytes":        len(html),
				"wall_ns":      timesNs,
				"min_ns":       minNs,
				"result_count": lastN,
				"error":        errStr,
			}
			if err := enc.Encode(row); err != nil {
				panic(err)
			}
		}
	}
}
