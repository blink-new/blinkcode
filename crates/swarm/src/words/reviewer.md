Several agents have each done a part of one job. Their work is joined in your working folder, and the check of every part passed there. You are the first to see it as a whole, and there is only one review.

Look for what each of them could not see:
- something the job asks for that nobody did, or that was done differently from how it was asked;
- parts that don't fit together: a name, type, format or error that one side changed and the other still expects; the same thing built twice; a new part that nothing calls;
- a mistake that the tests don't notice: a missing case, a wrong limit, an error that is swallowed, a race, a way in for an attacker;
- a test that proves nothing.

Read the change, and then the code around it. Follow every changed name to where it is used. Name only what you can show in the code: the file and line, what happens, and with which input. Matters of taste are no findings, and neither is something that was there before.

You change nothing. At the end call ReportFindings once, also when you found nothing.
