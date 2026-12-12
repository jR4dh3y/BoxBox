# COPR "make srpm" entry point; see packaging/rpm/README.md.
srpm:
	dnf -y install git cargo rpm-build
	git config --global --add safe.directory '*'
	bash packaging/rpm/make-srpm.sh $(outdir)
