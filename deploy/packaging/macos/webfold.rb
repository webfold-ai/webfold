# TEMPLATE. Not submitted to any tap. Not tested with `brew install --build-from-source`.
# Blockers before use: (1) the Ptyktos git dependencies are private, so Homebrew's build sandbox
# cannot fetch them; (2) url and sha256 are placeholders for a tagged release that does not exist yet.
# Homebrew's `rust` may not match rust-toolchain.toml (1.97.0); if the build uses a different
# toolchain, switch to a rustup-based build.
class Webfold < Formula
  desc "Web extraction, document conversion and crawling engine"
  homepage "https://github.com/webfold-ai/webfold"
  url "https://github.com/webfold-ai/webfold/archive/refs/tags/v0.1.0.tar.gz"
  sha256 "REPLACE_WITH_RELEASE_TARBALL_SHA256"
  license "Apache-2.0"
  head "https://github.com/webfold-ai/webfold.git", branch: "main"

  depends_on "cmake" => :build
  depends_on "rust" => :build

  def install
    system "cargo", "install", "--locked", *std_cargo_args(path: "."), "--bin", "webfold"
    system "cargo", "install", "--locked", *std_cargo_args(path: "."), "--bin", "flaresolverr"
    system "cargo", "install", "--locked", *std_cargo_args(path: "."), "--bin", "webfold-mcp"
  end

  test do
    assert_predicate bin/"webfold", :exist?
    assert_predicate bin/"flaresolverr", :exist?
    assert_predicate bin/"webfold-mcp", :exist?
  end
end
