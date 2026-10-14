import { Row } from "./layout";
import { Calendar, MessageSquare, FaceSlightlySmilingPlus } from "../../icons/lucide";
import { StatItem } from "./stat-item";
import { Avatar } from "./avatar";
import { COLORS, TYPOGRAPHY } from "./constants";

interface FooterStatsProps {
    createdAt: string;
    authorHandle?: string;
    authorAvatarUrl?: string;
    reactionCount?: number;
    commentCount?: number;
}

export function FooterStats({
    createdAt,
    authorHandle,
    authorAvatarUrl,
    reactionCount,
    commentCount,
}: FooterStatsProps) {
    const dateObj = createdAt ? new Date(createdAt) : null;
    const isValidDate = dateObj && !isNaN(dateObj.getTime());
    const formattedDate = isValidDate
        ? new Intl.DateTimeFormat("en-GB", {
            day: "numeric",
            month: "short",
            year: "numeric",
        }).format(dateObj)
        : null;

    const handleLength = authorHandle?.length ?? 0;
    const showReactions = handleLength <= 16;
    const showComments = handleLength <= 11;

    return (
        <Row style={{ gap: 36 }}>
            {authorHandle && authorAvatarUrl ? (
                <Row style={{ gap: 14, alignItems: "center" }}>
                    <Avatar src={authorAvatarUrl} size={40} />
                    <span
                        style={{
                            ...TYPOGRAPHY.body,
                            color: COLORS.text,
                            maxWidth: 400,
                            lineClamp: 1,
                            display: "block",
                        }}>
                        {authorHandle}
                    </span>
                </Row>
            ) : null}
            {formattedDate ? <StatItem Icon={Calendar} value={formattedDate} /> : null}
            {showReactions && reactionCount ? (
                <StatItem Icon={FaceSlightlySmilingPlus} value={reactionCount} />
            ) : null}
            {showComments && commentCount ? (
                <StatItem Icon={MessageSquare} value={commentCount} />
            ) : null}
        </Row>
    );
}
