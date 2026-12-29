// Run beside the unmodified v0.2.33 catalog in a temporary Go module.
package main

import (
	"encoding/json"
	"os"

	"baseline/managementmcp"
)

func main() {
	if err := json.NewEncoder(os.Stdout).Encode(managementmcp.ToolCatalog()); err != nil {
		panic(err)
	}
}
