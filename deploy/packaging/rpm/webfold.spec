# NOT PUBLISHED: no Fedora, EPEL or COPR repository carries this package.
# UNVERIFIED: this spec has not been built. rpmbuild and a Fedora buildroot were not available.
#
# Offline build: Source0 is the tagged source; Source1 is a `cargo vendor --locked` tree, because
# Fedora buildroots have no network and webfold has git dependencies. Create Source1 as:
#   cargo vendor --locked vendor > /dev/null
#   tar -cJf webfold-%{version}-vendor.tar.xz vendor .cargo/config.toml
# where .cargo/config.toml is the source-replacement config `cargo vendor` prints (it must cover the
# git sources too).

%global debug_package %{nil}

Name:           webfold
Version:        0.1.0
Release:        1%{?dist}
Summary:        Web extraction, document conversion and crawling engine
License:        Apache-2.0
URL:            https://github.com/webfold-ai/webfold
Source0:        https://github.com/webfold-ai/webfold/archive/refs/tags/v%{version}.tar.gz#/%{name}-%{version}.tar.gz
Source1:        %{name}-%{version}-vendor.tar.xz

BuildRequires:  cargo
BuildRequires:  rust >= 1.97
BuildRequires:  gcc
BuildRequires:  gcc-c++
BuildRequires:  make
BuildRequires:  cmake
BuildRequires:  pkgconf-pkg-config

Requires:       curl
Requires:       gzip
Recommends:     libsecret

%description
webfold turns web pages and documents (PDF, DOCX, XLSX, CSV) into clean Markdown, separating page
content from chrome, and provides a crawler, a headless browser control (CDP) and an MCP server.

Installed binaries: webfold, webfold-mcp, flaresolverr, webfold-scanner. The webfold-mcp socket and
its per-connection service are installed but disabled.

%prep
%autosetup -n %{name}-%{version} -a 1
# Source1 carries vendor/ and .cargo/config.toml, which points Cargo at the vendored sources (no network).

%build
cargo build --release --locked --offline --bin webfold --bin webfold-mcp --bin flaresolverr --bin webfold-scanner

%install
install -Dpm 0755 target/release/webfold          %{buildroot}%{_bindir}/webfold
install -Dpm 0755 target/release/webfold-mcp      %{buildroot}%{_bindir}/webfold-mcp
install -Dpm 0755 target/release/flaresolverr     %{buildroot}%{_bindir}/flaresolverr
install -Dpm 0755 target/release/webfold-scanner  %{buildroot}%{_bindir}/webfold-scanner
install -Dpm 0644 deploy/packaging/man/webfold.1         %{buildroot}%{_mandir}/man1/webfold.1
install -Dpm 0644 deploy/packaging/systemd/webfold-mcp@.service %{buildroot}%{_unitdir}/webfold-mcp@.service
install -Dpm 0644 deploy/packaging/systemd/webfold-mcp.socket   %{buildroot}%{_unitdir}/webfold-mcp.socket
install -Dpm 0644 deploy/packaging/licenses/LICENSE              %{buildroot}%{_licensedir}/%{name}/LICENSE
install -Dpm 0644 deploy/packaging/rpm/90-webfold.preset %{buildroot}%{_presetdir}/90-webfold.preset

%check
# Not run: the tests need network, a Chromium endpoint and IPv6 loopback (see flake.nix testSkip).

%post
%systemd_post webfold-mcp.socket webfold-mcp@.service

%preun
%systemd_preun webfold-mcp.socket webfold-mcp@.service

%postun
%systemd_postun_with_restart webfold-mcp.socket webfold-mcp@.service

%files
%license %{_licensedir}/%{name}/LICENSE
%license NOTICE THIRD-PARTY-NOTICES.md
%license docs/third-party/tapflow-MIT.txt
%doc README.md
%{_bindir}/webfold
%{_bindir}/webfold-mcp
%{_bindir}/flaresolverr
%{_bindir}/webfold-scanner
%{_mandir}/man1/webfold.1*
%{_unitdir}/webfold-mcp@.service
%{_unitdir}/webfold-mcp.socket
%{_presetdir}/90-webfold.preset

%changelog
* Fri Nov 06 2026 TODO(owner) <packaging@webfold.invalid> - 0.1.0-1
- Initial packaging skeleton. Not built, not published.
