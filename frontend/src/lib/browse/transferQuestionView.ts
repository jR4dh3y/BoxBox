import type { EntrySide, JobAnswer, JobQuestion } from '#lib/api/jobQuestions.js';
import { fileDate, type DateFormat } from '#lib/utils/dateFormat.js';
import { formatFileSize } from '#lib/utils/format.js';
import { answersFor } from './transferBatches';

/** What the question dialog shows for one question. */
export interface QuestionView {
	title: string;
	/** A failure's message. */
	detail?: string;
	rows: { label: string; value: string }[];
	choices: { answer: JobAnswer; label: string; variant: 'primary' | 'secondary' }[];
	/** Whether "Do this for the rest" applies. */
	canApplyToRest: boolean;
}

const LABELS: Record<JobAnswer, string> = {
	skip: 'Skip',
	rename: 'Rename',
	replace: 'Replace',
	merge: 'Merge',
	retry: 'Retry',
	continue: 'Transfer anyway'
};

function lastSegment(path: string): string {
	return path.split('/').filter(Boolean).at(-1) ?? path;
}

function describe(side: EntrySide, dateFormat: DateFormat): string {
	const date = fileDate(side.modified, dateFormat, true);
	return side.isDir ? `Folder · ${date}` : `${formatFileSize(side.size)} · ${date}`;
}

/** The default answer: Merge for two folders, Replace for a file, Retry for a failure. */
function primaryAnswer(question: JobQuestion, answers: readonly JobAnswer[]): JobAnswer {
	switch (question.kind) {
		case 'conflict':
			return answers.includes('merge')
				? 'merge'
				: answers.includes('replace')
					? 'replace'
					: 'rename';
		case 'failed':
			return 'retry';
		case 'noSpace':
			return 'continue';
	}
}

export function questionView(question: JobQuestion, dateFormat: DateFormat): QuestionView {
	const answers = answersFor(question);
	const primary = primaryAnswer(question, answers);
	const choices: QuestionView['choices'] = answers.map((answer) => ({
		answer,
		label: LABELS[answer],
		variant: answer === primary ? 'primary' : 'secondary'
	}));
	switch (question.kind) {
		case 'conflict':
			return {
				title: `“${question.name}” is already in ${lastSegment(question.parent)}`,
				rows: [
					{ label: 'Already there', value: describe(question.existing, dateFormat) },
					{ label: 'Coming in', value: describe(question.incoming, dateFormat) },
					{ label: 'Rename makes', value: question.renameTo }
				],
				choices,
				canApplyToRest: true
			};
		case 'failed':
			return {
				title: `Could not transfer “${lastSegment(question.path)}”`,
				detail: question.error,
				rows: [],
				choices,
				canApplyToRest: true
			};
		case 'noSpace':
			return {
				title: 'Not enough space',
				rows: [
					{ label: 'Needed', value: formatFileSize(question.needed) },
					{ label: 'Free', value: formatFileSize(question.free) }
				],
				choices,
				canApplyToRest: false
			};
	}
}
