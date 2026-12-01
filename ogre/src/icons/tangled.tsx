import { h } from "preact";
import bookSvg from "../../../icons/svg/book.svg";
import branchSvg from "../../../icons/svg/branch.svg";
import calendarSvg from "../../../icons/svg/calendar.svg";
import checkSvg from "../../../icons/svg/check.svg";
import clockSvg from "../../../icons/svg/clock.svg";
import codeSvg from "../../../icons/svg/code.svg";
import commitSvg from "../../../icons/svg/commit.svg";
import crossSvg from "../../../icons/svg/cross.svg";
import diffSvg from "../../../icons/svg/diff.svg";
import fileCodeSvg from "../../../icons/svg/file-code.svg";
import issueClosedSvg from "../../../icons/svg/issue-closed.svg";
import issueSvg from "../../../icons/svg/issue.svg";
import mergeSvg from "../../../icons/svg/merge.svg";
import peopleSvg from "../../../icons/svg/people.svg";
import personSvg from "../../../icons/svg/person.svg";
import playSvg from "../../../icons/svg/play.svg";
import pullSvg from "../../../icons/svg/pull.svg";
import reloadSvg from "../../../icons/svg/reload.svg";
import roundSvg from "../../../icons/svg/round.svg";
import smilePlusSvg from "../../../icons/svg/smile-plus.svg";
import speechSvg from "../../../icons/svg/speech.svg";
import starSvg from "../../../icons/svg/star.svg";
import statusCancelledSvg from "../../../icons/svg/status-cancelled.svg";
import statusPendingSvg from "../../../icons/svg/status-pending.svg";
import statusTimeoutSvg from "../../../icons/svg/status-timeout.svg";
import stringSvg from "../../../icons/svg/string.svg";

interface IconProps {
  size: number;
  color: string;
}

function createIcon(svg: string) {
  const viewBox = svg.match(/viewBox="([^"]*)"/)?.[1];
  const paths = [...svg.matchAll(/<path\s([^>]*?)\/?>/g)].map(([, attrs]) =>
    Object.fromEntries(
      [...attrs.matchAll(/([\w-]+)="([^"]*)"/g)].map(([, key, value]) => [key, value]),
    ),
  );
  if (!viewBox || !paths.length) throw new Error("Icon SVG has no viewBox or paths");

  return function Icon({ size, color }: IconProps) {
    return h(
      "svg",
      {
        xmlns: "http://www.w3.org/2000/svg",
        width: size,
        height: size,
        viewBox,
        fill: color,
      },
      paths.map((attrs, i) => h("path", { key: i, ...attrs })),
    );
  };
}

export const Book = createIcon(bookSvg);
export const Branch = createIcon(branchSvg);
export const Calendar = createIcon(calendarSvg);
export const Check = createIcon(checkSvg);
export const Clock = createIcon(clockSvg);
export const Code = createIcon(codeSvg);
export const Commit = createIcon(commitSvg);
export const Cross = createIcon(crossSvg);
export const Diff = createIcon(diffSvg);
export const FileCode = createIcon(fileCodeSvg);
export const Issue = createIcon(issueSvg);
export const IssueClosed = createIcon(issueClosedSvg);
export const Merge = createIcon(mergeSvg);
export const People = createIcon(peopleSvg);
export const Person = createIcon(personSvg);
export const Play = createIcon(playSvg);
export const Pull = createIcon(pullSvg);
export const Reload = createIcon(reloadSvg);
export const Round = createIcon(roundSvg);
export const SmilePlus = createIcon(smilePlusSvg);
export const Speech = createIcon(speechSvg);
export const Star = createIcon(starSvg);
export const StatusCancelled = createIcon(statusCancelledSvg);
export const StatusPending = createIcon(statusPendingSvg);
export const StatusTimeout = createIcon(statusTimeoutSvg);
export const StringIcon = createIcon(stringSvg);

export type IconComponent = typeof Star;
