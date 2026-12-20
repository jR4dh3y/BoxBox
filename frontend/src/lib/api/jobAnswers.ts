/**
 * Answers to asking jobs; only the question dialog loads this.
 */

import { api } from './client';
import type { JobAnswer } from './jobQuestions';
import { jobEndpoint, parseJob, type Job } from './jobs';
import { parseRemotePath } from './remotePaths';

/**
 * Answer the question a waiting job asks
 * POST /api/v1/jobs/:id/answer
 */
export async function answerJob(
	jobId: string,
	questionId: string,
	answer: JobAnswer,
	applyToRest: boolean
): Promise<Job> {
	return parseJob(
		await api.post<unknown>(`${jobEndpoint(jobId)}/answer`, { questionId, answer, applyToRest }),
		parseRemotePath(jobId)
	);
}
