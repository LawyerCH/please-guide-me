import { useEffect, useId } from "react";
import { t } from "../../i18n";
import { KiriIcon } from "../../components/KiriIcons";
import { useDialogFocusTrap } from "../../settings/useDialogFocusTrap";
import licenseData from "./licenses.generated.json";
import "./license.css";

interface LicenseDialogProps {
  onClose(): void;
}

export function LicenseDialog({ onClose }: LicenseDialogProps) {
  const titleId = useId();
  const dialogRef = useDialogFocusTrap<HTMLDivElement>();
  const dependencyGroups = [
    { id: "javascript", label: t("JavaScript"), packages: licenseData.packages.npm, open: true },
    { id: "rust", label: t("Rust"), packages: licenseData.packages.cargo, open: false },
  ];

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    dialog.focus();
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented) {
        event.preventDefault();
        onClose();
      }
    };
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, [dialogRef, onClose]);

  return (
    <div
      className="kiri-settings-dialog-backdrop"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        ref={dialogRef}
        className="kiri-settings-dialog license-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        tabIndex={-1}
      >
        <header className="license-dialog__header">
          <div>
            <p className="license-dialog__eyebrow">please-guide-me</p>
            <h2 id={titleId}>{t("Open Source Licenses")}</h2>
          </div>
          <button
            type="button"
            className="kiri-license-dialog__close"
            aria-label={t("Close")}
            onClick={onClose}
          >
            <KiriIcon name="xmark" size={16} />
          </button>
        </header>

        <div className="license-dialog__body">
          <section className="license-section" aria-labelledby={`${titleId}-project`}>
            <h3 id={`${titleId}-project`}>{t("Project license")}</h3>
            <div className="license-card license-card--project">
              <div className="license-card__head">
                <strong>{licenseData.project.name}</strong>
                <span className="license-pill license-pill--project">{t("All rights reserved")}</span>
              </div>
              <p>
                {t(
                  "please-guide-me's own code, branding, and documentation are currently proprietary. All rights are reserved, and no open-source license is granted for these parts yet.",
                )}
              </p>
            </div>
          </section>

          <section className="license-section" aria-labelledby={`${titleId}-upstream`}>
            <h3 id={`${titleId}-upstream`}>{t("Upstream and bundled components")}</h3>
            <p className="license-section__note">
              {t(
                "Third-party and upstream components remain under their own licenses; the terms below do not change them.",
              )}
            </p>
            <div className="license-stack">
              {licenseData.upstream.map((component) => (
                <article className="license-card" key={component.id}>
                  <div className="license-card__head">
                    <div>
                      <h4>{component.name}</h4>
                      {component.version && <span className="license-card__meta">{component.version}</span>}
                    </div>
                    <span className="license-pill">{component.license}</span>
                  </div>
                  <div className="license-card__meta">
                    <span>{component.url}</span>
                    <span aria-hidden="true">·</span>
                    <code>{component.notice}</code>
                  </div>
                  <details className="license-text">
                    <summary>
                      {t("View license text")} · {component.license}
                    </summary>
                    <pre>{licenseData.texts[component.textKey as keyof typeof licenseData.texts]}</pre>
                  </details>
                </article>
              ))}
            </div>
          </section>

          <section className="license-section" aria-labelledby={`${titleId}-dependencies`}>
            <h3 id={`${titleId}-dependencies`}>{t("Third-party dependencies")}</h3>
            <div className="license-stack">
              {dependencyGroups.map((group) => (
                <details className="license-deps" key={group.id} open={group.open}>
                  <summary>
                    <span>{group.label}</span>
                    <span className="license-deps__count">{group.packages.length}</span>
                  </summary>
                  <ul className="license-deps__list">
                    {group.packages.map((pkg) => (
                      <li key={`${pkg.name}@${pkg.version}`}>
                        <span className="license-deps__name">
                          <strong>{pkg.name}</strong>
                          <span>{pkg.version}</span>
                        </span>
                        <span className="license-pill license-pill--muted">{pkg.license}</span>
                      </li>
                    ))}
                  </ul>
                </details>
              ))}
            </div>
          </section>
        </div>
      </div>
    </div>
  );
}
