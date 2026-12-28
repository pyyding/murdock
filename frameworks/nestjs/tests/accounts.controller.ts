import { Controller, Get, Post, Put } from '@nestjs/common';
import { Mutation, Query, ResolveField, Resolver } from '@nestjs/graphql';
import { Cron } from '@nestjs/schedule';

@Controller(['accounts', 'account'])
export class AccountsController {
  @Get(':id/balances')
  @UseGuards(AuthGuard)
  public async getBalances() {}

  @Post()
  public async create() {}

  @Put(':id')
  public async update() {}

  private helper() {}
}

@Resolver(() => Workspace)
export class WorkspaceResolver {
  @Query(() => Workspace)
  async currentWorkspace() {}

  @Mutation(() => Workspace, { name: 'renameWorkspace' })
  async rename() {}

  @ResolveField(() => String)
  inviteHash() {}

  @Cron('0 * * * *')
  async sweep() {}
}
