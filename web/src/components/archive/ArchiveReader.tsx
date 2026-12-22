import { useRef } from "react";
import { useTranslation } from "react-i18next";
import { TbArchiveOff } from "react-icons/tb";
import { useArchivedPost } from "../../hooks/usePosts";
import { useUnarchivePost } from "../../hooks/usePostMutations";
import { useShortcutHandler } from "../../hooks/useShortcuts";
import { useWideImages } from "../../hooks/useWideImages";
import { formatDateTime } from "../../utils/utils";
import { extractHlsVideo } from "../../utils/hls";
import { ReaderPane } from "../layout/ReaderPane";
import { SanitizedHtml } from "../common/SanitizedHtml";
import { HlsVideo } from "../common/HlsVideo";
import { PostSource } from "../posts/PostSource";
import { ShareByEmail } from "../posts/ShareByEmail";
import type { PostId } from "../../types/PostId";
import { useIsMobile } from "../../hooks/useIsMobile";

interface Props {
  postId: PostId | null;
  onClose: () => void;
  width?: number;
}

export function ArchiveReader({ postId, onClose, width }: Props) {
  const { t } = useTranslation();
  const { data: archive, isLoading } = useArchivedPost(postId ?? undefined);
  const { mutate: unarchive } = useUnarchivePost();

  // Unarchiving removes the post from this list, so close its reader too.
  function unarchiveAndClose() {
    if (archive) unarchive(archive.id, { onSuccess: onClose });
  }

  const originalLinkRef = useRef<HTMLAnchorElement>(null);

  useShortcutHandler("toggle_archive", unarchiveAndClose);
  useShortcutHandler("open_original", () => originalLinkRef.current?.click());

  const bodyRef = useRef<HTMLDivElement>(null);
  useWideImages(bodyRef, archive?.id);

  const isMobile = useIsMobile();

  if (!postId) return null;

  const rawBody = archive?.content ?? archive?.description;
  const video = rawBody ? extractHlsVideo(rawBody) : null;
  const body = video?.html ?? rawBody;
  const date = formatDateTime(archive?.published_at ?? null);

  const actions = archive && (
    <>
      <button
        className="pane-reader-archive archived"
        onClick={unarchiveAndClose}
        aria-label={t("archive.reader.unarchive")}
        title={t("archive.reader.unarchive")}
      >
        <TbArchiveOff />
      </button>

      <ShareByEmail title={archive.title} url={archive.url} bodyRef={bodyRef} />

      {!isMobile && rawBody && <PostSource html={rawBody} />}
    </>
  );

  return (
    <ReaderPane width={width} onClose={onClose} actions={actions} isLoading={isLoading} notFound={!isLoading && !archive} notFoundMessage={t("archive.reader.not_found")}>
      {archive && (
        <div className="post-reader">
          <h1 className="post-reader-title">
            {archive.title ?? t("archive.reader.untitled")}
            {archive.url && (
              <a
                ref={originalLinkRef}
                className="post-reader-original"
                href={archive.url}
                target="_blank"
                rel="noopener noreferrer"
                aria-label={t("archive.reader.open_original")}
                title={t("archive.reader.open_original")}
              >
                ↗
              </a>
            )}
          </h1>
          <div className="post-reader-meta">
            {archive.authors && <div className="post-reader-detail">{archive.authors}</div>}
            {date && <div className="post-reader-detail">{date}</div>}
          </div>
          {video && <HlsVideo src={video.src} poster={video.poster} />}
          {body && (
            <SanitizedHtml ref={bodyRef} className="post-reader-body" html={body} />
          )}
        </div>
      )}
    </ReaderPane>
  );
}
