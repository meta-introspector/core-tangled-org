import { sendWeeklySeoReport } from "../src/report";

const res = await sendWeeklySeoReport({}, { dryRun: true });
console.log(JSON.stringify(res.payload, null, 2));
