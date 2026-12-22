import type { RefObject } from "react";
import { useTranslation } from "react-i18next";
import { TbMailForward } from "react-icons/tb";
import { buildPostMailto } from "../../utils/email";

interface Props {
  title?: string;
  url?: string;
  bodyRef: RefObject<HTMLElement | null>;
}

export function ShareByEmail({ title = "", url = "", bodyRef }: Props) {
  const { t } = useTranslation();
  const label = t("post.reader.share_by_email");

  function share() {
    // Read the rendered, sanitized text only on demand, preserving paragraphs.
    window.location.assign(buildPostMailto(title, url, bodyRef.current?.innerText ?? ""));
  }

  return (
    <button className="pane-reader-share" onClick={share} aria-label={label} title={label}>
      <TbMailForward />
    </button>
  );
}
