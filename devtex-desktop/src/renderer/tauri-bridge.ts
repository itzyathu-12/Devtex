import type { GitHubConnectionStatus, GitHubProfile, GitHubRepository, GitHubRepositoryResult } from '../../shared/github'
import type { GitDiffResult, GitRepositoryState } from '../../shared/git'
import type {
  AIProviderId,
  AppPreferences,
  AppRuntimeInfo,
  GeminiChatRequest,
  GeminiChatResponse,
  GeminiStatus,
  GeminiTestResult,
  ProjectBugScanResult,
  ProjectFileEditRequest,
  ProjectFileEditResult,
  ProjectFileReadRequest,
  ProjectFileReadResult,
  RepoOrganizationApplyRequest,
  RepoOrganizationApplyResult,
  WorkspaceProject
} from '../../shared/settings'

declare global {
  interface Window {
    __TAURI__?: {
      core: {
        invoke<T>(command: string, args?: Record<string, unknown>): Promise<T>
      }
    }
  }
}

const tauri = window.__TAURI__
if (tauri) {
  const invoke = <T>(command: string, args?: Record<string, unknown>): Promise<T> =>
    tauri.core.invoke<T>(command, args)

  const unavailable = (feature: string): Error =>
    new Error(`${feature} is not migrated to the Rust service layer yet. No credentials or data were sent.`)

  const getPreferences = (): Promise<AppPreferences> =>
    invoke<AppPreferences>('get_preferences')

  const savePreferences = (preferences: AppPreferences): Promise<AppPreferences> =>
    invoke<AppPreferences>('save_preferences', { preferences })

  const getAIStatus = async (): Promise<GeminiStatus> => {
    const preferences = await getPreferences()
    const provider = preferences.aiProvider
    const labels: Record<AIProviderId, string> = {
      gemini: 'Google Gemini',
      groq: 'Groq',
      openai: 'OpenAI'
    }
    const credentialState = await invoke<'missing' | 'stored' | 'unreadable'>(
      'get_ai_credential_state',
      { provider }
    ).catch(() => 'unreadable' as const)
    const platform = navigator.platform || 'unknown'
    const backend = platform.toLowerCase().includes('win')
      ? 'Windows Credential Manager'
      : platform.toLowerCase().includes('mac')
        ? 'macOS Keychain'
        : 'Linux Secret Service'
    return {
      provider,
      providerLabel: labels[provider],
      configured: credentialState === 'stored',
      model: preferences.providerModels[provider],
      credentialState,
      storageContext: {
        userDataDirectory: 'OS-managed credential store',
        platform,
        packaged: import.meta.env.PROD,
        backend
      }
    }
  }

  const credentialFailure = {
    success: false as const,
    category: 'credential' as const,
    message: 'The Rust AI request could not be completed. Your saved credential remains in the OS secure store.',
    retryable: false,
    attempts: 0
  }

  const disconnected: GitHubConnectionStatus = {
    connected: false,
    connecting: false,
    message: 'GitHub authentication is not migrated to Rust yet.'
  }

  const activateProject = (path: string): Promise<unknown> =>
    invoke('project_open', { path })

  const api: DevtexAuthAPI = {
    getGitStatus: async (path: string): Promise<GitRepositoryState> => {
      await activateProject(path)
      return invoke<GitRepositoryState>('git_status_for_project', { path })
    },
    getGitDiff: async (request: { path: string; filePath: string; staged?: boolean }): Promise<GitDiffResult> => {
      await activateProject(request.path)
      const diff = await invoke<string>('git_diff_for_project', {
        path: request.path,
        filePath: request.filePath,
        staged: request.staged ?? false
      })
      return { path: request.filePath, staged: request.staged ?? false, diff }
    },
    stageGitFiles: async (request) => {
      await activateProject(request.path)
      await invoke<void>('git_stage_files', { path: request.path, files: request.files })
    },
    unstageGitFiles: async (request) => {
      await activateProject(request.path)
      await invoke<void>('git_unstage_files', { path: request.path, files: request.files })
    },
    commitGitChanges: async (request) => {
      await activateProject(request.path)
      await invoke<string>('git_commit_changes', { path: request.path, message: request.message })
    },
    switchGitBranch: async (request) => {
      await activateProject(request.path)
      await invoke<void>('git_switch_branch', {
        path: request.path,
        branch: request.branch,
        create: request.create ?? false
      })
    },
    syncGitRepository: async (request) => {
      await activateProject(request.path)
      await invoke<void>('git_sync_repository', { path: request.path, action: request.action })
    },
    setGitRemote: async (request) => {
      await activateProject(request.path)
      await invoke<void>('git_set_remote', {
        path: request.path,
        name: request.name,
        url: request.url
      })
    },
    initializeGitRepository: async (request) => {
      await activateProject(request.path)
      await invoke<void>('git_initialize_repository', {
        path: request.path,
        branch: request.branch ?? null
      })
    },
    openExternal: async (url) => {
      const parsed = new URL(url)
      if (parsed.protocol !== 'https:' || parsed.username || parsed.password) {
        throw new Error('Only HTTPS external links without embedded credentials are allowed.')
      }
      window.open(parsed.toString(), '_blank', 'noopener,noreferrer')
    },
    onAuthCallback: () => () => undefined,
    connectGitHubRepositories: async () => disconnected,
    connectGitHubWithToken: async (_token: string) => {
      throw unavailable('GitHub token authentication')
    },
    createGitHubRepository: async (_request: { name: string; description?: string; isPrivate: boolean }): Promise<GitHubRepository> => {
      throw unavailable('GitHub repository creation')
    },
    cloneGitHubRepository: async (_url: string): Promise<WorkspaceProject | null> => {
      throw unavailable('GitHub repository cloning')
    },
    getGitHubRepositories: async (): Promise<GitHubRepositoryResult> => ({
      ...disconnected,
      repositories: []
    }),
    getGitHubProfile: async (): Promise<GitHubProfile | null> => null,
    getRuntimeInfo: (): Promise<AppRuntimeInfo> => invoke<AppRuntimeInfo>('get_runtime_info'),
    getPreferences,
    savePreferences,
    getAIStatus,
    setAIProvider: async (provider: AIProviderId): Promise<GeminiStatus> => {
      const preferences = await getPreferences()
      preferences.aiProvider = provider
      await savePreferences(preferences)
      return getAIStatus()
    },
    saveAIKey: async (key: string): Promise<GeminiStatus> => {
      const preferences = await getPreferences()
      await invoke<void>('save_ai_key', { provider: preferences.aiProvider, key })
      return getAIStatus()
    },
    removeAIKey: async (): Promise<GeminiStatus> => {
      const preferences = await getPreferences()
      await invoke<void>('remove_ai_key', { provider: preferences.aiProvider })
      return getAIStatus()
    },
    setAIModel: async (model: string): Promise<GeminiStatus> => {
      const preferences = await getPreferences()
      const provider = preferences.aiProvider
      preferences.providerModels[provider] = model
      if (provider === 'gemini') preferences.geminiModel = model
      await savePreferences(preferences)
      return getAIStatus()
    },
    testAIConnection: async (): Promise<GeminiTestResult> => {
      try {
        return await invoke<GeminiTestResult>('test_ai_connection')
      } catch (error) {
        return {
          ...credentialFailure,
          category: 'request',
          message: error instanceof Error ? error.message : 'Could not start the AI connection test.'
        }
      }
    },
    sendAIChat: async (request: GeminiChatRequest): Promise<GeminiChatResponse> => {
      try {
        return await invoke<GeminiChatResponse>('send_ai_chat', { request })
      } catch (error) {
        return {
          ...credentialFailure,
          category: 'request',
          message: error instanceof Error ? error.message : 'Could not start the AI request.'
        }
      }
    },
    readProjectFile: async (request: ProjectFileReadRequest): Promise<ProjectFileReadResult> => {
      try {
        return await invoke<ProjectFileReadResult>('read_project_file', {
          projectPath: request.projectPath,
          filePath: request.filePath
        })
      } catch (error) {
        return {
          success: false,
          error: error instanceof Error ? error.message : 'Could not read the selected project file.'
        }
      }
    },
    applyProjectFileEdit: async (request: ProjectFileEditRequest): Promise<ProjectFileEditResult> => {
      try {
        return await invoke<ProjectFileEditResult>('apply_project_file_edit', { request })
      } catch (error) {
        return {
          success: false,
          error: error instanceof Error ? error.message : 'Could not apply the reviewed file modification.'
        }
      }
    },
    getRepoOrganizerContext: async (_projectPath: string): Promise<string> => {
      throw unavailable('Repository organizer')
    },
    applyRepoOrganization: async (request: RepoOrganizationApplyRequest): Promise<RepoOrganizationApplyResult> => ({
      success: false,
      applied: [],
      failed: request.operations.map((operation) => ({
        id: operation.id,
        error: unavailable('Repository organization writes').message
      }))
    }),
    scanProjectForBugs: async (_projectPath: string): Promise<ProjectBugScanResult> => ({
      success: false,
      bugs: [],
      scannedFilesCount: 0,
      summary: 'The Rust project analysis service is not migrated yet.',
      error: unavailable('Project bug scanning').message
    }),
    getIgnoredBugs: async () => (await getPreferences()).ignoredBugs ?? [],
    ignoreBug: async (identifiers) => {
      const preferences = await getPreferences()
      const additions = Array.isArray(identifiers) ? identifiers : [identifiers]
      preferences.ignoredBugs = [...new Set([...(preferences.ignoredBugs ?? []), ...additions.map((id) => id.trim()).filter(Boolean)])]
      await savePreferences(preferences)
      return preferences.ignoredBugs ?? []
    },
    unignoreBug: async (identifier) => {
      const preferences = await getPreferences()
      preferences.ignoredBugs = (preferences.ignoredBugs ?? []).filter((id) => id !== identifier)
      await savePreferences(preferences)
      return preferences.ignoredBugs ?? []
    },
    disconnectGitHubRepositories: async () => disconnected,
    openGitHubRepository: async (url) => {
      const parsed = new URL(url)
      if (parsed.protocol !== 'https:' || parsed.hostname !== 'github.com' || parsed.username || parsed.password) {
        throw new Error('Only GitHub HTTPS repository URLs can be opened.')
      }
      window.open(parsed.toString(), '_blank', 'noopener,noreferrer')
    },
    getProjects: (): Promise<WorkspaceProject[]> => invoke<WorkspaceProject[]>('get_projects'),
    chooseAndAddProject: (): Promise<WorkspaceProject[] | null> =>
      invoke<WorkspaceProject[] | null>('choose_and_add_project'),
    removeProject: (id: string): Promise<WorkspaceProject[]> =>
      invoke<WorkspaceProject[]>('remove_project', { id }),
    onGitHubConnectionChanged: () => () => undefined
  }

  window.api = api
}
