import { sendWeeklySeoReport } from "../src/report";

const res = await sendWeeklySeoReport({}, { dryRun: true, mockGsc: true });
console.log(JSON.stringify(res.payload, null, 2));
